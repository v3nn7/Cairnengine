use super::*;
use glam::Quat;

#[path = "probe.rs"]
mod probe;

fn plant(key: u32, model: Mat4, phase: f32) -> Placement {
    Placement {
        key: BatchKey::new(RenderQueue::Opaque, key, 7, 0),
        instance: InstanceRaw {
            model: model.to_cols_array_2d(),
            color: [0.45, 0.6, 0.38, 0.75],
            pbr: [0.7, 0.02, 0.95, 1.0],
        },
        min: Vec3::new(-0.5, -0.25, -0.2),
        max: Vec3::new(0.75, 1.75, 0.1),
        phase,
        flexibility: 0.8,
    }
}

#[test]
fn one_batch_per_part_and_stable_per_plant_data() {
    let p = plant(3, Mat4::IDENTITY, 0.75);
    let q = plant(1, Mat4::from_translation(Vec3::Z), -0.75);
    let mut lod = p;
    lod.key.lod = 1;
    let result = prepare([p, q, lod, p]).unwrap().unwrap().compacted;
    assert_eq!(result.visible_count(), 4);
    assert_eq!(result.batch_count(), 3);
    assert_eq!(result.batches[0].key, q.key);
    assert_eq!(result.batches[1].key, p.key);
    assert_eq!(result.batches[1].first_instance, 1);
    assert_eq!(result.batches[1].instance_count, 2);
    assert_eq!(result.batches[2].key, lod.key);
    let first = result.instances[0];
    assert_eq!(first.color, q.instance.color);
    assert_eq!(first.pbr, q.instance.pbr);
    assert_eq!(first.model.map(|c| c[3]), [-0.25, 0.5, 0.25, 0.8]);
    for (original, packed) in q.instance.model.iter().zip(first.model) {
        assert_eq!(original[..3], packed[..3]);
    }
    assert_eq!(std::mem::size_of::<InstanceRaw>(), 96);
    assert_eq!(InstanceRaw::layout().array_stride, 96);
}

#[test]
fn transformed_bounds_cover_all_corners_and_wind_reaches_into_view() {
    let model = Mat4::from_scale_rotation_translation(
        Vec3::new(-1.5, 2.0, 0.5),
        Quat::from_rotation_z(0.5) * Quat::from_rotation_y(0.7),
        Vec3::new(10.0, 2.0, 0.0),
    );
    let p = plant(1, model, 0.3);
    let (_, bounds) = p.pack().unwrap();
    for x in [p.min.x, p.max.x] {
        for y in [p.min.y, p.max.y] {
            for z in [p.min.z, p.max.z] {
                let v = model.transform_point3(Vec3::new(x, y, z));
                assert!(v.cmpge(bounds.min - Vec3::splat(1e-5)).all());
                assert!(v.cmple(bounds.max + Vec3::splat(1e-5)).all());
            }
        }
    }
    let view = CullingFrustum::from_view_proj(Mat4::IDENTITY);
    let edge = plant(1, Mat4::from_translation(Vec3::new(1.8, 0.0, 0.3)), 0.2);
    let chunk = prepare([p, edge]).unwrap().unwrap();
    assert!(!chunk.bounds.visible(&view, 0.0));
    assert!(chunk.bounds.visible(&view, 0.4));
}

#[test]
fn empty_and_invalid_submissions_do_not_make_broken_draws() {
    assert!(prepare([]).unwrap().is_none());
    let valid = plant(1, Mat4::IDENTITY, 0.0);
    for mutate in [
        (|p: &mut Placement| p.max.y = p.min.y) as fn(&mut Placement),
        |p| p.min.x = f32::NAN,
        |p| p.instance.model[2] = p.instance.model[0],
        |p| p.instance.model[1][3] = 1.0,
        |p| p.instance.pbr[2] = f32::INFINITY,
        |p| p.key.mesh_id = u32::MAX,
        |p| p.key.queue = RenderQueue::Transparent,
        |p| p.phase = f32::NAN,
        |p| p.flexibility = 1.1,
    ] {
        let mut invalid = valid;
        mutate(&mut invalid);
        assert!(prepare([valid, invalid]).is_err());
    }
}

#[test]
fn composed_scene_wgsl_validates() {
    let source = format!("{}\n{WGSL}", include_str!("../shader.wgsl"));
    crate::shader_check::validate_wgsl_source(&source, "scene + foliage").unwrap();
    crate::shader_check::validate_wgsl_source(
        &format!("{source}\n{}", include_str!("probe.wgsl")),
        "foliage probe",
    )
    .unwrap();
}
