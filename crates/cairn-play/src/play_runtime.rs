//! One local Play session: movement, blocks, physics and the first-person view.
//! The windowed Player, headless simulation and editor Play all run exactly this code.
use crate::{
    block_play::{BlockPlay, Value},
    play_articulation::PlayArticulation,
};
use anyhow::Result;
use cairn_dynamics::PhysicsWorld;
use cairn_scene::{FlyCamera, PlayEvent, PlayInput, PlaySession, Scene, play_session::WalkDriver};
use glam::Vec3;
use std::{collections::HashSet, path::Path};

/// Longest frame that Play simulates. The rest of a stall is dropped.
const MAX_FRAME: f32 = 0.1;

pub fn clamp_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.clamp(0., MAX_FRAME)
    } else {
        0.
    }
}

/// Name of a physical key as block scripts and input bindings spell it, from the `Debug`
/// form of a winit `KeyCode`: `KeyW` is `W`, `Digit1` is `1`, others stay as they are.
pub fn key_name(code: &impl std::fmt::Debug) -> String {
    let s = format!("{code:?}");
    s.strip_prefix("Key")
        .or_else(|| s.strip_prefix("Digit"))
        .unwrap_or(&s)
        .to_owned()
}

/// Whether the main camera asks for a captured cursor, so the mouse looks without a button.
pub fn wants_cursor_capture(scene: &Scene, player: Option<u64>) -> bool {
    scene
        .entities
        .iter()
        .find(|e| Some(e.id) == player)
        .is_some_and(|e| matches!(e.tag.as_str(), "CinematicWalk" | "FirstPersonCursor"))
}

/// Sets the view of a camera entity. False when it has no camera.
fn look_through(scene: &Scene, id: u64, camera: &mut FlyCamera) -> bool {
    let Some(e) = scene.entities.iter().find(|e| e.id == id) else {
        return false;
    };
    let Some(c) = &e.camera_component else {
        return false;
    };
    camera.position = scene.world_position(id);
    // PlaySession and FlyCamera share this yaw convention.
    camera.yaw = e.rotation_deg.y.to_radians();
    camera.pitch = e.rotation_deg.x.to_radians();
    camera.fov_y_radians = c.fov_deg.clamp(15., 120.).to_radians();
    camera.near = c.near.max(0.01);
    camera.far = c.far.max(camera.near + 0.01);
    camera.is_2d = false;
    true
}
/// The first view of a Play started now. False without a main camera.
pub fn opening_view(scene: &Scene, camera: &mut FlyCamera) -> bool {
    let main =
        |e: &&cairn_scene::scene::Entity| e.camera_component.as_ref().is_some_and(|c| c.is_main);
    let player = scene.entities.iter().find(main);
    player.is_some_and(|e| look_through(scene, e.id, camera))
}

pub struct PlayRuntime {
    session: PlaySession,
    physics: PhysicsWorld,
    remainder: f64,
    articulated_remainder: f64,
    articulation: Option<PlayArticulation>,
    checkpoint_active: bool,
    cosmetic_walk: WalkView,
    view_decor: Vec<ViewDecor>,
    blocks: BlockPlay,
}

/// What happened during one [`PlayRuntime::step`].
#[derive(Debug, Default)]
pub struct PlayFrame {
    pub events: Vec<PlayEvent>,
    /// Lines from `say` blocks.
    pub said: Vec<String>,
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
        if dt <= 0. {
            return;
        }
        let moved = if distance.is_finite() && distance <= 0.8 {
            distance.max(0.)
        } else {
            0.
        };
        self.phase = (self.phase + moved * 4.8).rem_euclid(std::f32::consts::TAU);
        let target = (moved / dt / 4.5).clamp(0., 1.);
        self.amount += (target - self.amount) * (1. - (-dt * 8.).exp());
    }
    fn angles(&self) -> (f32, f32) {
        if !self.active {
            return (0., 0.);
        }
        (
            self.phase.sin() * self.amount * 0.0045,
            (self.phase * 2.).cos() * self.amount * 0.006,
        )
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
        scene
            .entities
            .iter()
            .filter_map(|root| {
                if root.tag != "ViewDecor" || root.parent_id.is_some() || !inert_decor(root) {
                    return None;
                }
                // Validate every member of the hierarchy so even an accidental
                // collider or script under a decorative root forbids attachment.
                let mut ids = std::collections::BTreeSet::from([root.id]);
                let mut stack = vec![root.id];
                while let Some(parent) = stack.pop() {
                    for child in scene
                        .entities
                        .iter()
                        .filter(|e| e.parent_id == Some(parent))
                    {
                        if !inert_decor(child) || !ids.insert(child.id) {
                            return None;
                        }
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
            })
            .collect()
    }
    fn place(&self, scene: &mut Scene, camera: &FlyCamera) {
        // Use the actual FlyCamera basis; the authored camera entity uses a
        // different yaw convention. This also follows optional view sway.
        let basis = glam::Quat::from_mat3(&glam::Mat3::from_cols(
            camera.right(),
            camera.up(),
            -camera.forward(),
        ));
        let position = camera.position + basis * self.local_position;
        let orientation = basis * self.local_rotation;
        let (y, x, z) = orientation.to_euler(glam::EulerRot::YXZ);
        if let Some(e) = scene
            .entities
            .iter_mut()
            .find(|e| e.id == self.id && inert_decor(e))
        {
            e.position = position;
            e.rotation_deg = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
        }
    }
}

impl PlayRuntime {
    /// `root` is the folder searched for `articulation.json`.
    pub fn begin(scene: &Scene, root: &Path, gravity: Vec3, driver: WalkDriver) -> Result<Self> {
        let mut physics = PhysicsWorld::new();
        physics.gravity = gravity;
        Ok(Self {
            session: PlaySession::begin_with_walk_driver(scene, driver),
            physics,
            remainder: 0.,
            articulated_remainder: 0.,
            articulation: PlayArticulation::load(scene, root)?,
            checkpoint_active: false,
            cosmetic_walk: WalkView::default(),
            view_decor: ViewDecor::collect(scene),
            blocks: BlockPlay::default(),
        })
    }
    /// Makes random block values differ between interactive plays.
    pub fn randomize(&mut self) {
        self.blocks.randomize();
    }
    /// Advances one frame. Scripts run before this. `ticks` turns elapsed time into a number
    /// of rigid-body steps of `tick` seconds, keeping the fraction in its first argument.
    pub fn step(
        &mut self,
        scene: &mut Scene,
        mut input: PlayInput,
        keys: &HashSet<String>,
        tick: f32,
        ticks: impl FnOnce(&mut f64, f32) -> u8,
    ) -> Result<PlayFrame> {
        input.dt = clamp_dt(input.dt);
        let effects = self
            .blocks
            .step(scene, self.session.player_id, &input, keys);
        for (id, velocity) in effects.launches {
            self.physics.set_velocity(id, velocity);
        }
        let before = self.session.player_id.map(|id| scene.world_position(id));
        let events = self.session.step(scene, input);
        if let (Some(id), Some(before)) = (self.session.player_id, before) {
            let after = scene.world_position(id);
            let delta = after - before;
            let enabled = scene
                .entities
                .iter()
                .any(|e| e.id == id && e.tag == "CinematicWalk");
            self.cosmetic_walk.tick(
                glam::Vec2::new(delta.x, delta.z).length(),
                input.dt,
                enabled,
            );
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
        for _ in 0..ticks(&mut self.remainder, input.dt) {
            self.physics.step(scene, tick);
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
        Ok(PlayFrame {
            events,
            said: effects.said,
        })
    }
    pub fn sync_camera(&self, scene: &Scene, camera: &mut FlyCamera) -> bool {
        let id = self.session.player_id;
        if !id.is_some_and(|id| look_through(scene, id, camera)) {
            return false;
        }
        if self.cosmetic_walk.active {
            let (yaw_offset, pitch_offset) = self.cosmetic_walk.angles();
            camera.yaw += yaw_offset;
            camera.pitch =
                (camera.pitch + pitch_offset).clamp(-89_f32.to_radians(), 89_f32.to_radians());
        }
        true
    }
    pub fn player_id(&self) -> Option<u64> {
        self.session.player_id
    }
    pub fn player_hp(&self, scene: &Scene) -> Option<(f32, f32)> {
        self.session.player_hp(scene)
    }
    pub fn checkpoint_active(&self) -> bool {
        self.checkpoint_active
    }
    pub fn velocity(&self, id: u64) -> Vec3 {
        self.articulation
            .as_ref()
            .and_then(|r| r.velocity(id))
            .unwrap_or_else(|| self.physics.velocity(id))
    }
    pub fn articulation_report(&self, scene: &Scene) -> Option<serde_json::Value> {
        self.articulation.as_ref().map(|r| r.report(scene))
    }
    /// Value of a block variable, for diagnostics.
    pub fn block_variable(&self, name: &str) -> Option<&Value> {
        self.blocks.variable(name)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::scene::{BoxColliderComponent, CameraComponent, MeshKind, RigidbodyComponent};
    /// The Player's defaults: 60 Hz physics.
    struct Play(PlayRuntime);
    impl Play {
        fn begin(scene: &Scene) -> Result<Self> {
            let still = |_: [f32; 2], v: [f32; 2], dt: f32| (v, [v[0] * dt, v[1] * dt]);
            let gravity = Vec3::Y * -9.81;
            PlayRuntime::begin(scene, Path::new("."), gravity, still).map(Self)
        }
        fn step(&mut self, scene: &mut Scene, input: PlayInput) -> Result<PlayFrame> {
            let ticks = |rest: &mut f64, dt: f32| {
                *rest += f64::from(dt) * 60. + 1e-4;
                let n = rest.floor();
                *rest -= n;
                n as u8
            };
            self.0.step(scene, input, &HashSet::new(), 1. / 60., ticks)
        }
    }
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
        let mut runtime = Play::begin(&scene)?;
        let mut cam = FlyCamera::default();
        let mut opening = FlyCamera::default();
        assert!(opening_view(&scene, &mut opening) && runtime.0.sync_camera(&scene, &mut cam));
        assert_eq!(
            (opening.position, opening.yaw, opening.near),
            (cam.position, cam.yaw, cam.near)
        );
        for _ in 0..30 {
            runtime.step(
                &mut scene,
                PlayInput {
                    forward: true,
                    dt: 1. / 60.,
                    ..PlayInput::default()
                },
            )?;
            assert!(runtime.0.sync_camera(&scene, &mut cam));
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
        for _ in 0..120 {
            view.tick(0.08, 1. / 60., true);
        }
        let (yaw, pitch) = view.angles();
        assert!(yaw.abs() <= 0.0045 && pitch.abs() <= 0.006);
        assert!(yaw.abs() + pitch.abs() > 0.0001);
        for _ in 0..120 {
            view.tick(0., 1. / 60., true);
        }
        assert!(view.angles().0.abs() + view.angles().1.abs() < 0.00001);
        view.tick(1.0, 1. / 60., false);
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
        let mut runtime = Play::begin(&scene)?;
        assert_eq!(runtime.0.view_decor.len(), 1);
        for turns in [0., 110., -400., 800.] {
            runtime.step(
                &mut scene,
                PlayInput {
                    forward: true,
                    dt: 1. / 60.,
                    look_dx: turns,
                    look_dy: 6.,
                    ..Default::default()
                },
            )?;
            let mut cam = FlyCamera::default();
            assert!(runtime.0.sync_camera(&scene, &mut cam));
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
        let child =
            scene.add_entity_with_mesh("Solid child", Vec3::ZERO, MeshKind::Cube, Some(root));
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
        let mut runtime = Play::begin(&scene)?;
        runtime.step(
            &mut scene,
            PlayInput {
                dt: 1. / 60.,
                ..Default::default()
            },
        )?;
        let mut cam = FlyCamera::default();
        assert!(!runtime.0.sync_camera(&scene, &mut cam));
        Ok(())
    }
    #[test]
    fn blocks_launch_bodies_and_talk_through_the_shared_step() -> Result<()> {
        use cairn_components::comp_blocks::{Block, BlocksComponent, Op, Stack};
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        let id = scene.add_cube("Rocket", Vec3::Y * 5.);
        let e = &mut scene.entities[0];
        e.rigidbody = Some(RigidbodyComponent::default());
        e.blocks = Some(BlocksComponent {
            stacks: vec![Stack {
                blocks: vec![
                    Block::new(Op::WhenStart),
                    Block::new(Op::Push).with([0.0.into(), 30.0.into(), 0.0.into()]),
                    Block::new(Op::Say),
                ],
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut runtime = Play::begin(&scene)?;
        let mut said = vec![];
        for _ in 0..10 {
            let input = PlayInput {
                dt: 1. / 60.,
                ..Default::default()
            };
            said.extend(runtime.step(&mut scene, input)?.said);
        }
        assert_eq!(said, ["Rocket: Hello!"]);
        assert!(scene.world_position(id).y > 8.);
        assert!(runtime.0.velocity(id).y > 20.);
        Ok(())
    }
    #[test]
    fn keys_and_capture_follow_one_convention() {
        #[derive(Debug)]
        enum Code {
            KeyW,
            Digit7,
            ArrowUp,
        }
        let names = [Code::KeyW, Code::Digit7, Code::ArrowUp].map(|c| key_name(&c));
        assert_eq!(names, ["W", "7", "ArrowUp"]);
        assert_eq!(
            [clamp_dt(f32::NAN), clamp_dt(-1.), clamp_dt(9.)],
            [0., 0., MAX_FRAME]
        );
        let mut scene = Scene::default_demo();
        let id = scene.entities[0].id;
        assert!(!wants_cursor_capture(&scene, Some(id)));
        scene.entities[0].tag = "FirstPersonCursor".into();
        assert!(wants_cursor_capture(&scene, Some(id)) && !wants_cursor_capture(&scene, None));
    }
}
