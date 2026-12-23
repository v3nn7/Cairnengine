use super::*;
use crate::CameraUniform;
use bytemuck::Zeroable;
use glam::{Mat4, Vec3};

pub(super) fn view(eye: Vec3, target: Vec3, aspect: f32) -> CameraUniform {
    let vp = Mat4::perspective_rh(60_f32.to_radians(), aspect, 0.1, 256.0)
        * Mat4::look_at_rh(eye, target, Vec3::Y);
    let mut c = CameraUniform::zeroed();
    c.camera_pos = eye.extend(1.0).to_array();
    c.view_proj = vp.to_cols_array_2d();
    c.inv_view_proj = vp.inverse().to_cols_array_2d();
    c
}

fn camera() -> CameraUniform {
    let mut c = view(Vec3::ZERO, Vec3::NEG_Z, 1.0);
    c.debug_flags[1] = 4.0;
    c.point_light_pos = [[0.0, 0.0, -2.0, 5.0]; SLOTS];
    c.point_light_color = [[1.0; 4]; SLOTS];
    c
}

#[test]
fn combined_shader_and_layout() {
    let m = naga::front::wgsl::parse_str(VOLUME_WGSL)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(VOLUME_WGSL)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&m)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(VOLUME_WGSL)));
    assert_eq!(m.entry_points.len(), 2);
    assert_eq!(m.global_variables.len(), 2);
    let (_, uniform) = m
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("vl"))
        .unwrap();
    let naga::TypeInner::Struct { members, span } = &m.types[uniform.ty].inner else {
        panic!()
    };
    assert_eq!(*span as usize, size_of::<plan::Uniform>());
    assert_eq!(members[2].offset, 80);
    assert_eq!(size_of::<plan::Lamp>(), 64);
    assert_eq!(align_of::<plan::Uniform>(), 16);
}

#[test]
fn camera_slot_contract_with_parented_spot() {
    use cairn_scene::{FlyCamera, LightComponent, LightKind, Scene};
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    let root = scene.add_empty("root", None);
    scene.entities.last_mut().unwrap().rotation_deg.y = 90.0;
    let mut add = |kind, intensity, visible| {
        let id = scene.add_empty("lamp", Some(root));
        let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        e.visible = visible;
        e.light = Some(LightComponent {
            kind,
            intensity,
            color: [1.0; 3],
            range: 10.0,
        });
    };
    add(LightKind::Spot, 13.0, false);
    add(LightKind::Directional, 14.0, true);
    add(LightKind::Point, 0.0, true);
    add(LightKind::Spot, 4.0, true);
    add(LightKind::Point, 5.0, true);
    add(LightKind::Point, 6.0, true);
    add(LightKind::Spot, 7.0, true);
    let c = CameraUniform::from_camera_and_scene(&FlyCamera::default(), &scene, 1.0);
    assert_eq!(c.point_light_color.map(|v| v[3]), [0.0, 4.0, 5.0, 6.0]);
    let [
        Shape::Point,
        Shape::Spot { axis, inner, outer },
        Shape::Point,
        Shape::Point,
    ] = scene_shapes(&scene)
    else {
        panic!("slot drift")
    };
    assert!(axis.abs_diff_eq(Vec3::NEG_X, 1e-5));
    assert!(inner < outer);
}

#[test]
fn budget_priority_stable_ties_and_hard_limits() {
    let mut c = camera();
    c.point_light_color[2][3] = 2.0;
    let budget = Budget {
        max_lights: 2,
        max_samples: 599,
        ..Default::default()
    };
    let f = Frame::plan(&c, [Shape::Point; 4], [10, 10], budget).unwrap();
    assert_eq!(
        f.report(),
        Report {
            draws: 2,
            steps: [2, 0, 3, 0],
            sample_bound: 500,
            budget_drops: 2
        }
    );
    let huge = Budget {
        max_lights: u32::MAX,
        max_steps: u32::MAX,
        max_samples: u64::MAX,
        ..budget
    };
    let r = Frame::plan(&c, [Shape::Point; 4], [65535, 65535], huge)
        .unwrap()
        .report();
    assert_eq!(r.steps, [32; 4]);
    assert_eq!(r.sample_bound, 65535u64 * 65535 * 32 * 4);
    let small = Budget {
        max_samples: 199,
        ..budget
    };
    assert!(Frame::plan(&c, [Shape::Point; 4], [10, 10], small).is_none());
}

#[test]
fn disabled_invalid_and_offscreen_inputs_skip_work() {
    let mut c = camera();
    let plan = |camera: &CameraUniform, b| Frame::plan(camera, [Shape::Point; 4], [128, 128], b);
    for b in [
        Budget {
            max_steps: 0,
            ..Default::default()
        },
        Budget {
            max_samples: 0,
            ..Default::default()
        },
        Budget {
            max_lights: 0,
            ..Default::default()
        },
        Budget {
            max_distance_m: f32::NAN,
            ..Default::default()
        },
    ] {
        assert!(plan(&c, b).is_none());
    }
    c.debug_flags[0] = 1.0;
    assert!(plan(&c, Budget::default()).is_none());
    c.debug_flags[0] = 0.0;
    c.point_light_pos = [
        [0.0, 0.0, -90.0, 1.0],
        [15.0, 0.0, -1.0, 1.0],
        [0.0, 0.0, 4.0, 1.0],
        [0.0, 0.0, -1.0, 1.0],
    ];
    c.point_light_color[3][1] = f32::NAN;
    assert!(plan(&c, Budget::default()).is_none());
    c.point_light_color[3] = [1.0; 4];
    c.point_light_pos[3] = [1.0, 0.0, -8.0, 0.25];
    let f = plan(&c, Budget::default()).unwrap();
    assert_eq!(f.report().steps, [0, 0, 0, 12]);
    assert!(f.report().sample_bound < 12 * 128 * 128 / 16);
}

#[test]
fn bad_cones_and_mist_fall_back_safely() {
    let c = camera();
    let spot = |axis, inner, outer| Shape::Spot { axis, inner, outer };
    let bad = [
        spot(Vec3::ZERO, 0.1, 0.2),
        spot(Vec3::Y, 0.5, 0.4),
        spot(Vec3::X, 0.0, f32::NAN),
        Shape::Off,
    ];
    assert!(Frame::plan(&c, bad, [10, 10], Budget::default()).is_none());
    let m = Mist {
        base_m: 0.0,
        height_m: 10.0,
        extinction_per_m: 0.0,
        range_m: 100.0,
    };
    assert_eq!(m.overrides().unwrap()[2], ("CA_MIST_EXTINCTION", 0.0));
    assert!(Mist { height_m: 0.0, ..m }.overrides().is_none());
    assert!(
        Mist {
            extinction_per_m: f32::INFINITY,
            ..m
        }
        .overrides()
        .is_none()
    );
}

#[test]
fn projected_scissors_stay_inside_target_and_charge_actual_area() {
    let mut c = camera();
    c.point_light_pos = [
        [1.0, 0.0, -4.0, 3.0],
        [-1.0, 2.0, -4.0, 3.0],
        [0.0, -2.0, -4.0, 3.0],
        [0.0, 0.0, -2.0, 5.0],
    ];
    for size in [[1, 1], [17, 32], [640, 357], [1920, 1080], [3840, 2160]] {
        let f = Frame::plan(&c, [Shape::Point; 4], size, Budget::default()).unwrap();
        let mut cost = 0;
        for draw in &f.draws[..f.report().draws as usize] {
            let [x, y, w, h] = draw.rect;
            assert!(w > 0 && h > 0 && x + w <= size[0] && y + h <= size[1]);
            cost += u64::from(w) * u64::from(h) * u64::from(f.report().steps[draw.slot as usize]);
        }
        assert_eq!(f.report().sample_bound, cost);
        assert!(cost <= Budget::default().max_samples);
    }
}

#[test]
fn reserve_smaller_lights_if_largest_would_exhaust_budget() {
    let mut c = camera();
    c.debug_flags[1] = 2.0;
    c.point_light_pos[1] = [0.0, 0.0, -10.0, 0.2];
    let b = Budget {
        max_samples: 300,
        ..Budget::default()
    };
    let f = Frame::plan(&c, [Shape::Point; 4], [100, 100], b).unwrap();
    assert_eq!(f.report().steps, [0, 12, 0, 0]);
    assert_eq!(f.report().budget_drops, 1);
    c.inv_view_proj[2] = c.inv_view_proj[0];
    assert!(Frame::plan(&c, [Shape::Point; 4], [100, 100], b).is_none());
}

#[test]
fn cone_bounds_preserve_the_projected_interior() {
    let mut c = camera();
    c.debug_flags[1] = 1.0;
    c.point_light_pos[0] = [-0.8, 0.2, -6.0, 2.0];
    let origin = Vec3::new(-0.8, 0.2, -6.0);
    let vp = Mat4::from_cols_array_2d(&c.view_proj);
    for axis in [Vec3::Y, Vec3::NEG_Z, Vec3::new(1.0, -0.5, 0.8).normalize()] {
        for outer in [0.03, 0.45, 1.5] {
            let shape = Shape::Spot {
                axis,
                inner: 0.0,
                outer,
            };
            let f = Frame::plan(&c, [shape; 4], [512, 512], Budget::default()).unwrap();
            let [x, y, w, h] = f.draws[0].rect;
            let (u, v) = axis.any_orthonormal_pair();
            for i in 0..32 {
                let phi = i as f32 * std::f32::consts::TAU / 32.0;
                let edge = axis * outer.cos() + (u * phi.cos() + v * phi.sin()) * outer.sin();
                for r in [0.0, 1.0, 1.999] {
                    let p = vp.project_point3(origin + edge * r);
                    let px = (1.0 + p.x) * 256.0;
                    let py = (1.0 - p.y) * 256.0;
                    if (0.0..512.0).contains(&px) && (0.0..512.0).contains(&py) {
                        assert!((x as f32..=(x + w) as f32).contains(&px));
                        assert!((y as f32..=(y + h) as f32).contains(&py));
                    }
                }
            }
        }
    }
}
