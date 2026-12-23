use cairn_scene::{
    InterpolationMode, PlayInput, PlaySession, RotationTrack, Scene, Timeline, Vec3Track,
};
use glam::{Quat, Vec3};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
fn fixture() -> Scene {
    Scene::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/transform_tracks.cairn"))
        .unwrap()
}
fn dt(n: f32) -> PlayInput {
    PlayInput {
        dt: n,
        ..PlayInput::default()
    }
}
fn near(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 1e-4, "{a:?} != {b:?}");
}
static NEXT: AtomicU64 = AtomicU64::new(0);
fn temp() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "cairn-transform-{}-{}.cairn",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

#[test]
fn load_play_loop_and_save_authored_clip() {
    let mut scene = fixture();
    let mut play = PlaySession::begin(&scene);
    play.step(&mut scene, dt(0.5));
    near(scene.world_position(4), Vec3::new(1.25, 1.8, 0.));
    near(
        scene.entities.iter().find(|e| e.id == 4).unwrap().scale,
        Vec3::splat(0.24),
    );
    assert_eq!(scene.play_timeline.as_ref().unwrap().current_time, 0.0);
    play.step(&mut scene, dt(1.5));
    near(
        scene.world_position(4),
        Vec3::new(0.5, 1.8 - 3.0_f32.sqrt() / 2., 0.),
    );
    let dst = temp();
    scene.save(&dst).unwrap();
    let restored = Scene::load(&dst).unwrap();
    std::fs::remove_file(dst).unwrap();
    let clip = restored.play_timeline.unwrap();
    assert_eq!(
        (clip.rotation_tracks.len(), clip.scale_tracks.len()),
        (1, 1)
    );
    assert_eq!(clip.current_time, 0.);
}
#[test]
fn step_switches_at_an_interior_key_and_replacement_is_deterministic() {
    let mut t = Vec3Track::new(2, InterpolationMode::Step);
    for i in [2, 0, 1] {
        t.add_keyframe(i as f32, Vec3::splat(i as f32));
    }
    t.add_keyframe(1., Vec3::splat(8.));
    assert_eq!(t.keyframes.len(), 3);
    near(t.sample(0.999).unwrap(), Vec3::ZERO);
    near(t.sample(1.).unwrap(), Vec3::splat(8.));
    near(t.sample(1.9).unwrap(), Vec3::splat(8.));
    assert!(t.sample(f32::NAN).is_none());
}
#[test]
fn shortest_arc_and_antipodal_quaternions() {
    let mut t = RotationTrack::new(1, InterpolationMode::Linear);
    assert!(t.add_keyframe(0., Quat::from_rotation_y(170_f32.to_radians())));
    assert!(t.add_keyframe(2., Quat::from_rotation_y(-170_f32.to_radians())));
    near(t.sample(1.).unwrap() * Vec3::Z, Vec3::NEG_Z);
    let q = Quat::from_rotation_x(1.);
    assert!(t.add_keyframe(0., q));
    assert!(t.add_keyframe(2., -q));
    assert!((t.sample(1.).unwrap().dot(q).abs() - 1.).abs() < 1e-5);
    assert!(!t.add_keyframe(1., Quat::from_xyzw(0., 0., 0., 0.)));
}
#[test]
fn invalid_clip_rejected_on_disk_and_old_file_needs_no_timeline() {
    let mut s = fixture();
    let t = s.play_timeline.as_mut().unwrap();
    t.rotation_tracks[0].keyframes[1].time = 0.;
    let p = temp();
    assert!(s.save(&p).is_err());
    assert!(!p.exists());
    std::fs::write(&p, serde_json::to_string(&s).unwrap()).unwrap();
    assert!(Scene::load(&p).is_err());
    std::fs::remove_file(p).unwrap();
    s.play_timeline = None;
    let wire = serde_json::to_value(&s).unwrap();
    assert!(wire.get("play_timeline").is_none());
    let old: Scene = serde_json::from_value(wire).unwrap();
    assert!(old.play_timeline.is_none());
    let legacy: Timeline = serde_json::from_str(
        r#"{"position_tracks":[],"duration":2,"current_time":0,"looping":false,"playing":true}"#,
    )
    .unwrap();
    assert!(legacy.rotation_tracks.is_empty() && legacy.scale_tracks.is_empty());
}
#[test]
fn non_loop_finishes_at_exact_duration_and_nan_does_not_move_clock() {
    let mut s = fixture();
    let t = s.play_timeline.as_mut().unwrap();
    t.looping = false;
    t.advance(f32::NAN);
    assert_eq!(t.current_time, 0.);
    t.advance(2.);
    assert!(!t.playing);
    assert_eq!(t.current_time, 2.);
}
