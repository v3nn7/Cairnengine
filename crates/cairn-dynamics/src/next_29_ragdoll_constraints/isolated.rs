//! Standalone rustc --test entry point only. Keep out of the dynamics module tree.
//! Exercise the engine's existing motor, palette builder and the Naga validator in one test.
#![allow(dead_code)]

#[path = "mod.rs"]
mod next_29_ragdoll_constraints;
#[path = "../ragdoll.rs"]
mod ragdoll;
#[path = "../../../cairn-render/src/skinning.rs"]
mod skinning;

use glam::{Mat4, Quat, Vec3};
use next_29_ragdoll_constraints::{BLEND_WGSL, HingeBinding, RagdollAdapter, Rotations};
use ragdoll::{ActiveRagdoll, RagdollJoint};
use skinning::{BoneTransform, build_bone_palette};

#[test]
fn unordered_chain_tracks_motor_in_the_actual_skinning_palette() {
    // Tip, hinge, root and an unbound sibling. Root rotates the whole chain.
    let parents = [Some(1), Some(2), None, Some(2)];
    let mut ragdoll = ActiveRagdoll::new();
    ragdoll.add_joint(RagdollJoint::new("elbow", -2.0, 2.0, 80.0, 12.0));
    let mut adapter = RagdollAdapter::bind(
        &ragdoll,
        &parents,
        Rotations::Local(&[Quat::IDENTITY; 4]),
        &[HingeBinding {
            joint: 0,
            bone: 1,
            axis: Vec3::Z,
        }],
    )
    .unwrap();
    let mut bones = [BoneTransform::IDENTITY; 4];
    bones[0].translation = Vec3::X;
    bones[1].translation = Vec3::X;
    bones[2].rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    bones[2].translation = Vec3::X * 5.0;
    bones[3].translation = Vec3::Y;
    let mut local = bones.map(|b| b.rotation);
    let mut animation = local;
    animation[1] = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for _ in 0..180 {
        adapter
            .set_targets(&mut ragdoll, Rotations::Local(&animation))
            .unwrap();
        ragdoll.step(1.0 / 60.0);
    }
    adapter.apply_local(&ragdoll, &mut local, 1.0).unwrap();
    for (bone, rotation) in bones.iter_mut().zip(local) {
        bone.rotation = rotation;
    }
    let palette = build_bone_palette(&parents, &bones, &[Mat4::IDENTITY; 4]).unwrap();
    let origin = |i: usize| palette.matrices[i].transform_point3(Vec3::ZERO);
    assert!(origin(0).distance(Vec3::new(4.0, 1.0, 0.0)) < 1e-4);
    assert!(origin(1).distance(Vec3::new(5.0, 1.0, 0.0)) < 1e-4);
    assert!(origin(3).distance(Vec3::new(4.0, 0.0, 0.0)) < 1e-4);
}

#[test]
fn gpu_update_layout_and_shader_validate() {
    let module = naga::front::wgsl::parse_str(BLEND_WGSL).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap();
    let entry = &module.entry_points[0];
    assert_eq!(entry.name, "blend_ragdoll");
    assert_eq!(entry.workgroup_size, [64, 1, 1]);
    let (_, updates) = module
        .global_variables
        .iter()
        .find(|(_, var)| var.name.as_deref() == Some("updates"))
        .unwrap();
    let naga::TypeInner::Array { base, stride, .. } = module.types[updates.ty].inner else {
        panic!("expected a storage array")
    };
    assert_eq!(stride, 32);
    let naga::TypeInner::Struct { ref members, .. } = module.types[base].inner else {
        panic!("expected an update struct")
    };
    assert_eq!(
        members.iter().map(|m| m.offset).collect::<Vec<_>>(),
        [0, 16, 20, 24]
    );
}
