//! Opt-in authored articulation, with selected scene root bodies owned by the fixed-step runtime.
use anyhow::{Context, Result, anyhow, ensure};
use cairn_dynamics::{
    articulated_runtime::{ArticulatedRuntime, SkeletalRuntime},
    joint::Joint,
    next_29_ragdoll_constraints::HingeBinding,
    next_30_joint_limits::Settings,
    physics_runtime::{BodyId, PhysicsRuntime, Rigidbody},
    ragdoll::{ActiveRagdoll, RagdollJoint},
};
use cairn_scene::Scene;
use glam::{EulerRot, Quat, Vec3};
use serde::Deserialize;
use std::{collections::BTreeSet, path::Path};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    bodies: Vec<BodyConfig>,
    #[serde(default)]
    joints: Vec<Joint>,
    #[serde(default)]
    rigs: Vec<RigConfig>,
}
#[derive(Deserialize)]
struct BodyConfig {
    entity: u64,
    #[serde(default)]
    angular_velocity: [f32; 3],
}
#[derive(Deserialize)]
struct RigConfig {
    bones: Vec<u64>,
    bindings: Vec<Binding>,
    motors: Vec<RagdollJoint>,
    animated_euler_deg: Vec<[f32; 3]>,
}
#[derive(Deserialize)]
struct Binding {
    bone: usize,
    joint: usize,
    axis: [f32; 3],
}
struct Rig {
    ids: Vec<u64>,
    motor: SkeletalRuntime,
    animation: Vec<Quat>,
}
pub(super) struct SimArticulation {
    physics: PhysicsRuntime,
    articulated: ArticulatedRuntime,
    ids: Vec<(u64, BodyId, bool)>,
    rigs: Vec<Rig>,
    contacts: usize,
}
fn quat(e: Vec3) -> Quat {
    let r = Vec3::new(e.x.to_radians(), e.y.to_radians(), e.z.to_radians());
    Quat::from_euler(EulerRot::YXZ, r.y, r.x, r.z)
}
fn degrees(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}
impl SimArticulation {
    pub fn load(scene: &Scene, root: &Path) -> Result<Option<Self>> {
        let bytes = match std::fs::read(root.join("articulation.json")) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let cfg: Config = serde_json::from_slice(&bytes).context("decode articulation.json")?;
        let mut physics = PhysicsRuntime::default();
        let mut articulated = ArticulatedRuntime::default();
        let mut ids = Vec::new();
        let mut owners = BTreeSet::new();
        for item in cfg.bodies {
            let e = scene
                .entities
                .iter()
                .find(|e| e.id == item.entity)
                .context("missing articulated entity")?;
            ensure!(
                owners.insert(e.id) && e.parent_id.is_none() && e.camera_component.is_none(),
                "articulation requires distinct non-camera roots"
            );
            let col = e
                .box_collider
                .as_ref()
                .context("missing articulated collider")?;
            ensure!(
                col.center == Vec3::ZERO && !col.is_trigger && e.scale.min_element() > 0.0,
                "requires centered solid positive-scale box"
            );
            let half = col.size * e.scale * 0.5;
            ensure!(half.is_finite() && half.min_element() > 0.0, "invalid size");
            let dynamic = !e.is_static && e.rigidbody.as_ref().is_some_and(|r| !r.is_kinematic);
            let mut rb = if dynamic {
                let r = e.rigidbody.as_ref().unwrap();
                ensure!(r.mass.is_finite() && r.mass > 0.0, "invalid mass");
                let mut b = Rigidbody::new_dynamic(e.position, half, r.mass);
                b.use_gravity = r.use_gravity;
                b.linear_damping = r.drag;
                b
            } else {
                Rigidbody::new_static(e.position, half)
            };
            rb.restitution = 0.0;
            let id = physics.add_body(rb);
            articulated
                .bind(&physics, id, quat(e.rotation_deg))
                .context("bind body")?;
            if dynamic {
                ensure!(
                    articulated
                        .angular_mut(id)
                        .unwrap()
                        .set_angular_velocity(item.angular_velocity.into()),
                    "invalid angular velocity"
                );
            }
            ids.push((e.id, id, dynamic));
        }
        articulated.set_joints(cfg.joints);
        let mut rigs = Vec::new();
        for config in cfg.rigs {
            ensure!(
                config.bones.len() == config.animated_euler_deg.len(),
                "rig animation length mismatch"
            );
            let mut parents = Vec::new();
            let mut rest = Vec::new();
            for &id in &config.bones {
                let e = scene
                    .entities
                    .iter()
                    .find(|e| e.id == id)
                    .context("missing rig bone")?;
                ensure!(
                    owners.insert(id) && e.rigidbody.is_none() && e.camera_component.is_none(),
                    "rig ownership conflict"
                );
                parents.push(
                    e.parent_id
                        .and_then(|parent| config.bones.iter().position(|&id| id == parent)),
                );
                rest.push(quat(e.rotation_deg));
            }
            let bindings: Vec<_> = config
                .bindings
                .into_iter()
                .map(|b| HingeBinding {
                    bone: b.bone,
                    joint: b.joint,
                    axis: b.axis.into(),
                })
                .collect();
            let mut motors = ActiveRagdoll::new();
            for joint in config.motors {
                motors.add_joint(joint);
            }
            let motor = SkeletalRuntime::bind(motors, &parents, &rest, &bindings)?;
            rigs.push(Rig {
                ids: config.bones,
                motor,
                animation: config
                    .animated_euler_deg
                    .into_iter()
                    .map(|v| quat(v.into()))
                    .collect(),
            });
        }
        Ok(Some(Self {
            physics,
            articulated,
            ids,
            rigs,
            contacts: 0,
        }))
    }
    pub fn guard(&self, scene: &mut Scene, value: bool) {
        for &(entity, _, dynamic) in &self.ids {
            if dynamic {
                if let Some(r) = scene
                    .entities
                    .iter_mut()
                    .find(|e| e.id == entity)
                    .and_then(|e| e.rigidbody.as_mut())
                {
                    r.is_kinematic = value;
                }
            }
        }
    }
    pub fn step(&mut self, scene: &mut Scene) -> Result<()> {
        let (step, outcome) =
            self.articulated
                .step_fixed(&mut self.physics, Settings::default(), 0.05);
        outcome.map_err(|e| anyhow!("joint projection: {e:?}"))?;
        self.contacts = step.contacts.len();
        for &(entity, id, dynamic) in &self.ids {
            if dynamic {
                let e = scene
                    .entities
                    .iter_mut()
                    .find(|e| e.id == entity)
                    .context("articulated entity despawned")?;
                e.position = self.physics.get_body(id).unwrap().position;
                e.rotation_deg = degrees(self.articulated.angular(id).unwrap().rotation());
            }
        }
        for rig in &mut self.rigs {
            rig.motor.step_fixed(&self.physics, &rig.animation)?;
            let mut pose = rig.animation.clone();
            rig.motor.blend_pose(&mut pose, 1.0)?;
            for (&id, q) in rig.ids.iter().zip(pose) {
                scene
                    .entities
                    .iter_mut()
                    .find(|e| e.id == id)
                    .context("rig bone despawned")?
                    .rotation_deg = degrees(q);
            }
        }
        Ok(())
    }
    pub fn velocity(&self, id: u64) -> Option<Vec3> {
        let (_, id, _) = self.ids.iter().find(|(entity, _, _)| *entity == id)?;
        Some(self.physics.get_body(*id)?.linear_velocity)
    }
    pub fn report(&self, scene: &Scene) -> serde_json::Value {
        serde_json::json!({"contacts":self.contacts,"bodies":self.ids.iter().map(|(entity,id,_)|serde_json::json!({"entity":entity,"rotation_deg":scene.entities.iter().find(|e|e.id==*entity).unwrap().rotation_deg.to_array(),"angular_velocity":self.articulated.angular(*id).unwrap().angular_velocity().to_array()})).collect::<Vec<_>>(),"rigs":self.rigs.iter().map(|rig|rig.ids.iter().map(|id|serde_json::json!({"entity":id,"rotation_deg":scene.entities.iter().find(|e|e.id==*id).unwrap().rotation_deg.to_array()})).collect::<Vec<_>>()).collect::<Vec<_>>()})
    }
}
