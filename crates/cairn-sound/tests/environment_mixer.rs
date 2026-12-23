use cairn_scene::scene::{BoxColliderComponent, Scene};
use cairn_sound::acoustics::{AcousticsWorld, ReverbZone};
use cairn_sound::audio_mixer::{AudioBus, AudioMixer, VoiceParams};
use cairn_sound::environment::EnvironmentProbe;
use glam::Vec3;

fn empty() -> Scene {
    let mut s = Scene::default();
    s.entities.clear();
    s
}
fn volume(scene: &mut Scene, pos: Vec3, size: Vec3) -> u64 {
    let id = scene.add_cube("acoustic test surface", pos);
    let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
    e.box_collider = Some(BoxColliderComponent {
        center: Vec3::ZERO,
        size,
        is_trigger: false,
    });
    id
}
fn params(bus: AudioBus) -> VoiceParams {
    VoiceParams {
        bus,
        position: Some(Vec3::new(0.0, 0.0, -4.0)),
        looping: true,
        ..Default::default()
    }
}
fn energy(frames: &[[f32; 2]]) -> f32 {
    frames
        .iter()
        .map(|f| f[0] * f[0] + f[1] * f[1])
        .sum::<f32>()
        / frames.len() as f32
}

#[test]
fn transformed_box_muffles_only_crossing_segments() {
    let mut scene = empty();
    let parent = scene.add_cube("pivot", Vec3::new(0.0, 0.0, -2.0));
    let wall = volume(&mut scene, Vec3::ZERO, Vec3::new(0.3, 4.0, 6.0));
    let e = scene.entities.iter_mut().find(|e| e.id == wall).unwrap();
    e.parent_id = Some(parent);
    e.rotation_deg.y = 90.0;
    let mut probe = EnvironmentProbe::default();
    let voices = [
        (1, Vec3::new(0.0, 0.0, -4.0)),
        (2, Vec3::new(5.0, 0.0, 0.0)),
        (3, Vec3::new(0.0, 0.0, -2.0)),
    ];
    let f = probe.sample(&scene, Vec3::ZERO, &voices, None);
    assert!(f.path(1).unwrap().cutoff_hz < 2300.0);
    assert_eq!(f.path(2).unwrap().obstruction, 0.0);
    assert_eq!(f.path(3).unwrap().obstruction, 0.0);
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == wall)
        .unwrap()
        .box_collider
        .as_mut()
        .unwrap()
        .is_trigger = true;
    assert_eq!(
        probe
            .sample(&scene, Vec3::ZERO, &voices, None)
            .path(1)
            .unwrap()
            .obstruction,
        0.0
    );
}

#[test]
fn roof_and_walls_create_a_room_but_an_open_sky_does_not() {
    let mut s = empty();
    volume(&mut s, Vec3::new(3.0, 0.0, 0.0), Vec3::new(0.3, 5.0, 8.0));
    volume(&mut s, Vec3::new(-3.0, 0.0, 0.0), Vec3::new(0.3, 5.0, 8.0));
    let mut p = EnvironmentProbe::default();
    assert_eq!(p.sample(&s, Vec3::ZERO, &[], None).room.wet_mix, 0.0);
    volume(&mut s, Vec3::new(0.0, 2.0, 0.0), Vec3::new(8.0, 0.4, 8.0));
    assert!(p.sample(&s, Vec3::ZERO, &[], None).room.wet_mix > 0.20);
    assert_eq!(
        p.sample(&s, Vec3::new(15.0, 0.0, 0.0), &[], None)
            .room
            .wet_mix,
        0.0
    );
}
fn behind_wall(hz: f32, bus: AudioBus) -> (f32, f32) {
    let mut m = AudioMixer::new(48000);
    let samples = (0..4800)
        .map(|i| 0.1 * (std::f32::consts::TAU * hz * (i as f32) / 48000.0).sin())
        .collect();
    let v = m.play_voice(samples, params(bus));
    let mut a = vec![[0.0; 2]; 4800];
    m.render_frames(&mut a);
    let mut scene = empty();
    volume(
        &mut scene,
        Vec3::new(0.0, 0.0, -2.0),
        Vec3::new(5.0, 5.0, 0.5),
    );
    let mut probe = EnvironmentProbe::default();
    m.apply_environment(probe.sample(&scene, Vec3::ZERO, &[(v, Vec3::new(0.0, 0.0, -4.0))], None));
    let mut b = vec![[0.0; 2]; 4800];
    for _ in 0..4 {
        m.render_frames(&mut b);
    }
    ((energy(&b) / energy(&a)).sqrt(), (a[1][0] - b[1][0]).abs())
}
#[test]
fn walls_filter_actual_pcm_and_do_not_colour_music_or_ui() {
    let lo = behind_wall(100.0, AudioBus::Sfx).0;
    let hi = behind_wall(10000.0, AudioBus::Sfx).0;
    assert!((0.42..0.60).contains(&lo), "LF {lo}");
    assert!(hi < lo * 0.25, "HF {hi}, LF {lo}");
    assert!((behind_wall(10000.0, AudioBus::Ui).0 - 1.0).abs() < 0.00001);
    assert!((behind_wall(10000.0, AudioBus::Music).0 - 1.0).abs() < 0.00001);
}
#[test]
fn zone_creates_a_wet_tail_and_sfx_mute_suppresses_it() {
    let mut m = AudioMixer::new(48000);
    let scene = empty();
    let mut probe = EnvironmentProbe::default();
    let mut zones = AcousticsWorld::new();
    zones.add_zone(ReverbZone::new(
        4,
        "Gallery",
        Vec3::ZERO,
        1.0,
        5.0,
        0.6,
        1.8,
        0.9,
        1.0,
    ));
    m.apply_environment(probe.sample(&scene, Vec3::ZERO, &[], Some(&zones)));
    m.render_frames(&mut vec![[0.0; 2]; 12000]);
    let v = m.play_voice(
        vec![0.4],
        VoiceParams {
            looping: false,
            ..params(AudioBus::Sfx)
        },
    );
    m.apply_environment(probe.sample(
        &scene,
        Vec3::ZERO,
        &[(v, Vec3::new(0.0, 0.0, -4.0))],
        Some(&zones),
    ));
    let mut buf = vec![[0.0; 2]; 6000];
    m.render_frames(&mut buf);
    assert!(energy(&buf[1500..5500]) > 1e-8, "missing wet tail");
    m.set_bus_gain(AudioBus::Sfx, 0.0);
    m.render_frames(&mut buf);
    assert_eq!(energy(&buf), 0.0);
    m.stop_all_voices();
    m.set_bus_gain(AudioBus::Sfx, 1.0);
    m.render_frames(&mut buf);
    assert_eq!(energy(&buf), 0.0);
}
