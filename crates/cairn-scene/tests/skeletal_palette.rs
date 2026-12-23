use cairn_scene::{
    Entity, MeshKind, PlayInput, PlaySession, RigNode, Scene, SkeletonAsset, SkinJoint, Timeline,
    gltf_rig::decode_gltf_skin, scene_graph_eval::Transform,
};
use glam::{Mat4, Vec3};

const GLTF: &[u8] = include_bytes!("../examples/joint_palette.gltf");
const BIN: &[u8] = include_bytes!("../examples/joint_palette.bin");
fn assert_matrix(a: Mat4, b: Mat4) {
    for (x, y) in a.to_cols_array().into_iter().zip(b.to_cols_array()) {
        assert!((x - y).abs() < 2e-5, "{a:?} != {b:?}");
    }
}
fn assert_vec(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 2e-5, "{a:?} != {b:?}");
}
#[test]
fn actual_gltf_palette_has_joint_order_mesh_local_basis_and_animated_helper() {
    let (rig, clip) = decode_gltf_skin(GLTF, &[BIN], 0, 0, Some(0)).unwrap();
    let mut sampler = rig.bind_clip(&clip).unwrap();
    let rest = sampler.sample_at(0.).unwrap();
    assert_eq!(rest.len(), 2);
    assert_matrix(rest[0], Mat4::IDENTITY);
    assert_matrix(rest[1], Mat4::IDENTITY);
    let at_end = sampler.sample_at(2.).unwrap();
    assert_vec(
        at_end[0].transform_point3(Vec3::new(0., 2., 0.)),
        Vec3::new(-2., 2., 0.),
    );
    assert_vec(at_end[1].transform_point3(Vec3::X), Vec3::Y);
    // Sampling is absolute, not accumulated from the last frame.
    assert_matrix(sampler.sample_at(-1.).unwrap()[0], Mat4::IDENTITY);
    assert!(sampler.sample_at(f32::NAN).is_err());
}
#[test]
fn scene_play_clock_and_imported_joint_matrices_agree_after_parent_transform() {
    let (rig, clip) = decode_gltf_skin(GLTF, &[BIN], 0, 0, Some(0)).unwrap();
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    for (id, parent, pos) in [
        (0, Some(4), Vec3::X * 2.),
        (1, Some(2), Vec3::Y),
        (2, Some(3), Vec3::Y),
        (3, Some(4), Vec3::X * 2.),
        (4, None, Vec3::new(11., 0., 3.)),
    ] {
        let mut e = Entity::new(id, "node", pos, MeshKind::Cube);
        e.parent_id = parent;
        scene.entities.push(e);
    }
    scene.play_timeline = Some(clip.clone());
    let mut play = PlaySession::begin(&scene);
    let mut sampler = rig.bind_clip(&clip).unwrap();
    play.step(
        &mut scene,
        PlayInput {
            dt: 1.,
            ..Default::default()
        },
    );
    assert_eq!(play.timeline_time(), Some(1.));
    let pose = sampler.sample_at(play.timeline_time().unwrap()).unwrap();
    let inv_mesh = scene.world_matrix(0).inverse();
    assert_matrix(
        pose[0],
        inv_mesh * scene.world_matrix(1) * Mat4::from_translation(Vec3::NEG_Y * 2.),
    );
    assert_matrix(pose[1], inv_mesh * scene.world_matrix(3));
    assert_eq!(scene.play_timeline.unwrap().current_time, 0.);
}
fn bad_json(edit: impl FnOnce(&mut serde_json::Value)) -> bool {
    let mut d: serde_json::Value = serde_json::from_slice(GLTF).unwrap();
    edit(&mut d);
    decode_gltf_skin(&serde_json::to_vec(&d).unwrap(), &[BIN], 0, 0, Some(0)).is_err()
}
#[test]
fn rejects_broken_topology_incompatible_channels_and_truncated_buffers() {
    assert!(bad_json(
        |d| d["nodes"][1]["children"] = serde_json::json!([4])
    ));
    assert!(bad_json(
        |d| d["skins"][0]["joints"] = serde_json::json!([1, 1])
    ));
    assert!(bad_json(
        |d| d["animations"][0]["samplers"][0]["interpolation"] = "CUBICSPLINE".into()
    ));
    assert!(bad_json(|d| d["animations"][0]["channels"][1]["target"] =
        serde_json::json!({"node":2,"path":"translation"})));
    assert!(bad_json(|d| d["bufferViews"][2]["byteLength"] = 4.into()));
    assert!(bad_json(|d| d["accessors"][0]["count"] = 1.into()));
    assert!(decode_gltf_skin(GLTF, &[&BIN[..24]], 0, 0, Some(0)).is_err());
}
#[test]
fn no_inverse_binds_means_identity_and_unanimated_nodes_keep_rest() {
    let mut d: serde_json::Value = serde_json::from_slice(GLTF).unwrap();
    d["skins"][0]
        .as_object_mut()
        .unwrap()
        .remove("inverseBindMatrices");
    let (rig, rest) =
        decode_gltf_skin(&serde_json::to_vec(&d).unwrap(), &[BIN], 0, 0, None).unwrap();
    let mut sampler = rig.bind_clip(&rest).unwrap();
    let p = sampler.sample_at(0.).unwrap();
    assert_matrix(p[0], Mat4::from_translation(Vec3::Y * 2.));
    assert_matrix(p[1], Mat4::IDENTITY);
}
#[test]
fn rejects_singular_animated_mesh_without_poisoning_future_samples() {
    use cairn_scene::{InterpolationMode, Vec3Track};
    let rig = SkeletonAsset {
        mesh_node: 8,
        nodes: vec![RigNode {
            id: 8,
            parent: None,
            rest: Transform::IDENTITY,
        }],
        joints: vec![SkinJoint {
            node: 8,
            inverse_bind: Mat4::IDENTITY,
        }],
    }
    .compile()
    .unwrap();
    let mut key = Vec3Track::new(8, InterpolationMode::Step);
    key.add_keyframe(0., Vec3::ONE);
    key.add_keyframe(1., Vec3::ZERO);
    let clip = Timeline {
        duration: 2.,
        scale_tracks: vec![key],
        ..Timeline::default()
    };
    let mut sampler = rig.bind_clip(&clip).unwrap();
    assert!(sampler.sample_at(1.).is_err());
    assert_matrix(sampler.sample_at(0.).unwrap()[0], Mat4::IDENTITY);
}

#[test]
fn remaps_imported_joint_animations_to_scene_ids_without_collisions() {
    use cairn_scene::gltf_rig::decode_gltf_skin_for_scene as mapped;
    let (rig, clip) = mapped(GLTF, &[BIN], 0, 0, Some(0), &[90, 1, 333, 503, 7]).unwrap();
    assert_eq!(clip.position_tracks[0].entity_id, 333);
    assert_eq!(clip.rotation_tracks[0].entity_id, 503);
    let mut sampler = rig.bind_clip(&clip).unwrap();
    assert_vec(
        sampler.sample_at(2.).unwrap()[0].transform_point3(Vec3::Y * 2.),
        Vec3::new(-2., 2., 0.),
    );
    assert!(mapped(GLTF, &[BIN], 0, 0, Some(0), &[9; 5]).is_err());
    assert!(mapped(GLTF, &[BIN], 0, 0, None, &[8]).is_err());
}
