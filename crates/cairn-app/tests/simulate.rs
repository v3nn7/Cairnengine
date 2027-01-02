use cairn_scene::{AudioSourceComponent, BoxColliderComponent, RigidbodyComponent, Scene};
use glam::Vec3;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        // Tests run in parallel, and the clock can give two of them the same time.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "cairn-player-test-{}-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        for name in [
            "open.cairn",
            "closed.cairn",
            "clip.wav",
            "open.wav",
            "closed.wav",
            "audio-zones.json",
            "articulation.json",
        ] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}
fn run(scene: &Path, frames: &str, wav: Option<&Path>) -> serde_json::Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cairn-app"));
    cmd.arg("--scene")
        .arg(scene)
        .args(["--simulate", frames, "--report-bodies"]);
    if let Some(w) = wav {
        cmd.arg("--audio-out").arg(w);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn box_at(scene: &mut Scene, name: &str, pos: Vec3, size: Vec3, dynamic: bool) -> u64 {
    let id = scene.add_cube(name, pos);
    let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
    e.box_collider = Some(BoxColliderComponent {
        size,
        ..Default::default()
    });
    e.is_static = !dynamic;
    if dynamic {
        e.rigidbody = Some(RigidbodyComponent::default());
    }
    id
}
fn make_clip(path: &Path) {
    // Loopable 6 kHz test signal, authored as mono 16-bit at 48 kHz.
    let samples: Vec<i16> = (0..480)
        .map(|i| if i % 8 < 4 { 10000 } else { -10000 })
        .collect();
    let data = samples.len() as u32 * 2;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(48000u32.to_le_bytes());
    b.extend(96000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for x in samples {
        b.extend(x.to_le_bytes());
    }
    fs::write(path, b).unwrap();
}
fn rms_at_end(path: &Path) -> f64 {
    let b = fs::read(path).unwrap();
    assert_eq!(&b[..4], b"RIFF");
    assert_eq!(b.len(), 44 + 48000 * 4);
    let channel = b[44 + 24000 * 4..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f64::from(i16::from_le_bytes([p[2], p[3]])));
    (channel.map(|v| v * v).sum::<f64>() / 24000.).sqrt()
}
#[test]
fn saved_scene_dynamic_stack_settles_without_merging() {
    let temp = Temp::new();
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    box_at(&mut scene, "lower", Vec3::new(0., 0.5, 0.), Vec3::ONE, true);
    box_at(&mut scene, "upper", Vec3::new(0., 3., 0.), Vec3::ONE, true);
    let path = temp.0.join("open.cairn");
    scene.save(&path).unwrap();
    let result = run(&path, "180", None);
    let y = |i: usize| result["bodies"][i]["position"][1].as_f64().unwrap();
    assert!(
        (y(0) - 0.5).abs() < 0.015 && (y(1) - 1.5).abs() < 0.015,
        "{result}"
    );
    println!(
        "180-frame standalone stack: lower={:.4}, upper={:.4}",
        y(0),
        y(1)
    );
}

#[test]
fn saved_scene_uses_persistent_physics_and_obstructed_spatial_mix() {
    let temp = Temp::new();
    let dir = &temp.0;
    let mut s = Scene::default_demo();
    s.entities.clear();
    let id = box_at(&mut s, "crate", Vec3::new(8., 6., 0.), Vec3::ONE, true);
    box_at(
        &mut s,
        "platform",
        Vec3::new(8., 2., 0.),
        Vec3::new(4., 1., 4.),
        false,
    );
    let speaker = s.add_cube("speaker", Vec3::new(4., 0., 0.));
    s.entities
        .iter_mut()
        .find(|e| e.id == speaker)
        .unwrap()
        .audio_source = Some(AudioSourceComponent {
        clip: "clip.wav".into(),
        volume: 1.,
        looping: true,
        play_on_awake: true,
    });
    let open = dir.join("open.cairn");
    s.save(&open).unwrap();
    let original = fs::read(&open).unwrap();
    make_clip(&dir.join("clip.wav"));
    let mid = run(&open, "30", None);
    let body = &mid["bodies"][0];
    assert_eq!(body["id"], id);
    let y = body["position"][1].as_f64().unwrap();
    let v = body["velocity"][1].as_f64().unwrap();
    assert!(
        (y - 4.732875).abs() < 0.025 && (v + 4.905).abs() < 0.025,
        "{body}"
    );
    let settled = run(&open, "60", Some(&dir.join("open.wav")));
    assert!(
        (settled["bodies"][0]["position"][1].as_f64().unwrap() - 3.).abs() < 0.002,
        "{settled}"
    );
    assert_eq!(settled["bodies"][0]["velocity"][1], 0.);
    box_at(
        &mut s,
        "wall",
        Vec3::new(2., 0., 0.),
        Vec3::new(0.3, 4., 5.),
        false,
    );
    let closed = dir.join("closed.cairn");
    s.save(&closed).unwrap();
    run(&closed, "60", Some(&dir.join("closed.wav")));
    let open_rms = rms_at_end(&dir.join("open.wav"));
    let closed_rms = rms_at_end(&dir.join("closed.wav"));
    assert!(
        open_rms > 50. && closed_rms < open_rms * 0.65,
        "open {open_rms}, blocked {closed_rms}"
    );
    // An output collision must fail, including if somebody passes the original scene as the WAV.
    let collision = Command::new(env!("CARGO_BIN_EXE_cairn-app"))
        .arg("--scene")
        .arg(&open)
        .args(["--simulate", "1", "--audio-out"])
        .arg(&open)
        .output()
        .unwrap();
    assert!(!collision.status.success());
    assert_eq!(fs::read(&open).unwrap(), original);
    println!(
        "fixed-step body y={y:.4} vy={v:.4}; resting y=3; 6 kHz right-channel RMS open={open_rms:.1}, occluded={closed_rms:.1}"
    );
}

#[test]
fn authored_portal_changes_actual_wav_reverb_tail() {
    let tmp = Temp::new();
    let dir = &tmp.0;
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    let speaker = scene.add_cube("impulse", Vec3::new(0.0, 0.0, 0.0));
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == speaker)
        .unwrap()
        .audio_source = Some(AudioSourceComponent {
        clip: "clip.wav".into(),
        volume: 1.0,
        looping: false,
        play_on_awake: true,
    });
    let scene_path = dir.join("open.cairn");
    scene.save(&scene_path).unwrap();
    make_clip(&dir.join("clip.wav"));
    let clip_path = dir.join("clip.wav");
    let mut impulse = fs::read(&clip_path).unwrap();
    // Give the existing mixer parameter ramp time to settle before the impulse.
    let n = 4800usize;
    impulse.resize(44 + n * 2, 0);
    impulse[4..8].copy_from_slice(&(36 + n as u32 * 2).to_le_bytes());
    impulse[40..44].copy_from_slice(&(n as u32 * 2).to_le_bytes());
    impulse[44..].fill(0);
    impulse[44 + 2400 * 2..46 + 2400 * 2].copy_from_slice(&25000i16.to_le_bytes());
    fs::write(clip_path, impulse).unwrap();
    let zone = |id, center, wet, decay| serde_json::json!({"id":id,"name":"room","center":center,"inner_radius":6.0,"outer_radius":8.0,"room_size":0.8,"decay_sec":decay,"wet_mix":wet,"dry_mix":1.0,"enabled":true});
    let config = |openness| serde_json::json!({"zones":[zone(1,[-3.0,0.0,0.0],0.0,0.4),zone(2,[3.0,0.0,0.0],0.8,2.8)],"rooms":[{"zone":1,"min":[-6.0,-2.0,-3.0],"max":[0.1,2.0,3.0],"fade":0.0},{"zone":2,"min":[0.1,-2.0,-3.0],"max":[6.0,2.0,3.0],"fade":0.0}],"portals":[{"id":7,"zones":[1,2],"center":[0.1,0.0,0.0],"normal":[1.0,0.0,0.0],"up":[0.0,1.0,0.0],"half_extents":[1.0,1.5,2.0],"openness":openness}]});
    let sidecar = dir.join("audio-zones.json");
    fs::write(&sidecar, serde_json::to_vec(&config(0.0)).unwrap()).unwrap();
    run(&scene_path, "15", Some(&dir.join("closed.wav")));
    fs::write(&sidecar, serde_json::to_vec(&config(1.0)).unwrap()).unwrap();
    run(&scene_path, "15", Some(&dir.join("open.wav")));
    let tail = |name: &str| {
        let b = fs::read(dir.join(name)).unwrap();
        b[44 + 4000 * 4..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| f64::from(i16::from_le_bytes([p[0], p[1]])).powi(2))
            .sum::<f64>()
    };
    let closed = tail("closed.wav");
    let open = tail("open.wav");
    assert!(
        closed == 0.0 && open > 100.0,
        "closed tail={closed}, open tail={open}"
    );
}

#[test]
fn authored_articulation_drives_actual_scene_transforms_once() {
    let tmp = Temp::new();
    let dir = &tmp.0;
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    let anchor = box_at(&mut scene, "anchor", Vec3::ZERO, Vec3::splat(0.1), false);
    let body = box_at(&mut scene, "body", Vec3::X * 2.0, Vec3::splat(0.1), true);
    let bone = scene.add_empty("bone", None);
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == body)
        .unwrap()
        .rigidbody
        .as_mut()
        .unwrap()
        .use_gravity = false;
    let spec = serde_json::json!({"bodies":[{"entity":anchor},{"entity":body,"angular_velocity":[0.0,1.0,0.0]}],"joints":[{"BallSocket":{"body_a":0,"body_b":1,"anchor_a":[1.0,0.0,0.0],"anchor_b":[0.0,0.0,0.0],"compliance":0.0}}],"rigs":[{"bones":[bone],"bindings":[{"bone":0,"joint":0,"axis":[0.0,0.0,1.0]}],"motors":[{"name":"hinge","angle":0.0,"angular_velocity":0.0,"target_angle":0.0,"min_angle":-1.0,"max_angle":1.0,"stiffness":80.0,"damping":12.0,"max_torque":1000.0}],"animated_euler_deg":[[0.0,0.0,45.0]]}]});
    fs::write(
        dir.join("articulation.json"),
        serde_json::to_vec(&spec).unwrap(),
    )
    .unwrap();
    let path = dir.join("open.cairn");
    scene.save(&path).unwrap();
    let report = run(&path, "30", None);
    let position = report["bodies"][0]["position"][0].as_f64().unwrap();
    let rotation = report["articulation"]["bodies"][1]["rotation_deg"][1]
        .as_f64()
        .unwrap();
    let bone_angle = report["articulation"]["rigs"][0][0]["rotation_deg"][2]
        .as_f64()
        .unwrap();
    assert!(
        (position - 1.0).abs() < 0.01 && rotation > 15.0 && bone_angle > 20.0,
        "{report}"
    );
}
