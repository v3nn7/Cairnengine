//! Optional rustc --test entry point. It links prebuilt dependencies only.
//! This file is outside the library module graph, so cairn-dynamics does
//! not acquire a dependency on Naga.
#![allow(dead_code)]

#[path = "../joint.rs"]
mod joint;
#[path = "mod.rs"]
mod next_28_angular_body;
#[path = "../physics_runtime.rs"]
mod physics_runtime;

#[cfg(angular_gpu)]
mod gpu_readback;

#[cfg(angular_joint_pass)]
#[path = "../next_30_joint_limits/mod.rs"]
mod next_30_joint_limits;

fn row_shader() -> String {
    use next_28_angular_body::ANGULAR_WGSL;
    format!(
        "{ANGULAR_WGSL}\n{}",
        r#"
        @group(0) @binding(0) var<storage, read> bodies: array<AngularBodyGpu>;
        @group(0) @binding(1) var<storage, read_write> rows: array<vec4<f32>>;
        @compute @workgroup_size(1)
        fn sample_row(@builtin(global_invocation_id) id: vec3<u32>) {
            let b = bodies[id.x];
            let center = vec3<f32>(1.0, 2.0, 3.0);
            let r = cairn_angular_world_position(b, center, vec3<f32>(0.0, 0.5, 0.0)) - center;
            let v = cairn_angular_point_velocity(b, vec3<f32>(0.0), r);
            let k = cairn_angular_inverse_mass(b, r, vec3<f32>(1.0, 0.0, 0.0));
            rows[id.x] = vec4<f32>(v, k);
        }
        "#
    )
}

#[test]
fn angular_wgsl_validates_with_storage_buffer_and_matches_host_layout() {
    use glam::{Quat, Vec3};
    use next_28_angular_body::AngularBody;

    let shader = row_shader();
    let module = naga::front::wgsl::parse_str(&shader)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&shader)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&shader)));

    let (_, ty) = module
        .types
        .iter()
        .find(|(_, t)| t.name.as_deref() == Some("AngularBodyGpu"))
        .expect("angular state");
    let naga::TypeInner::Struct { members, span } = &ty.inner else {
        panic!("AngularBodyGpu must be a struct");
    };
    let host = AngularBody::new(Quat::IDENTITY, Vec3::ONE).gpu_lanes();
    assert_eq!(*span as usize, std::mem::size_of_val(&host));
    assert_eq!(members.len(), host.len());
    for (i, name) in ["rotation", "momentum", "inverse_inertia"]
        .iter()
        .enumerate()
    {
        assert_eq!(members[i].name.as_deref(), Some(*name));
        assert_eq!(
            members[i].offset as usize,
            i * std::mem::size_of_val(&host[i])
        );
    }
}

#[cfg(angular_joint_pass)]
#[test]
fn angular_weld_cancels_predicted_spin() {
    use glam::{Quat, Vec3};
    use joint::{FixedJoint, Joint};
    use next_28_angular_body::AngularBody;
    use next_30_joint_limits::{JointPass, RuntimeBody, Settings};
    use physics_runtime::{PhysicsRuntime, Rigidbody};

    let mut runtime = PhysicsRuntime::default();
    let fixed = runtime.add_body(Rigidbody::new_static(Vec3::ZERO, Vec3::ONE));
    let id = runtime.add_body(Rigidbody::new_dynamic(
        Vec3::ZERO,
        Vec3::new(1.0, 2.0, 3.0),
        1.0,
    ));
    let mut spin = AngularBody::from_rigidbody(runtime.get_body(id).unwrap(), Quat::IDENTITY);
    let dt = runtime.config().fixed_dt;
    assert!(spin.set_angular_velocity(3.0 * Vec3::Y));
    assert!(spin.integrate_momentum(dt, 0.0));
    assert!(spin.integrate_orientation(dt));
    assert!(spin.rotation().angle_between(Quat::IDENTITY) > 0.01);
    let mut slots = [
        RuntimeBody {
            id: fixed,
            rotation: Quat::IDENTITY,
            inv_inertia: Vec3::ZERO,
        },
        RuntimeBody {
            id,
            rotation: spin.rotation(),
            inv_inertia: spin.inverse_inertia_local(),
        },
    ];
    let weld = Joint::Fixed(FixedJoint::new(
        0,
        1,
        Vec3::ZERO,
        Vec3::ZERO,
        Quat::IDENTITY,
    ));
    let report = JointPass::default()
        .project_runtime(&mut runtime, &mut slots, &[weld], Settings::default())
        .unwrap();
    assert!(report.converged);
    assert!(spin.commit_projection(slots[1].rotation, dt));
    assert!(
        spin.rotation().abs_diff_eq(Quat::IDENTITY, 1e-5),
        "{:?}",
        spin.rotation()
    );
    assert!(
        spin.angular_velocity().length() < 1e-4,
        "{:?}",
        spin.angular_velocity()
    );
    assert_eq!(slots[0].rotation, Quat::IDENTITY);
}
