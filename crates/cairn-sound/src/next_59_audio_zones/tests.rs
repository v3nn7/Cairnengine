use super::*;
use crate::audio_mixer::{AudioBus, AudioMixer, MixerListener, VoiceParams};
use crate::environment::EnvironmentProbe;
use cairn_scene::scene::{BoxColliderComponent, Scene};

fn assert_room(actual: ReverbParams, expected: ReverbParams) {
    for (a, b) in [
        (actual.wet_mix, expected.wet_mix),
        (actual.dry_mix, expected.dry_mix),
        (actual.decay_sec, expected.decay_sec),
        (actual.room_size, expected.room_size),
    ] {
        assert!((a - b).abs() < 1e-5, "{actual:?} vs {expected:?}");
    }
}

// Intentionally overlapping spheres. With the boxes installed only the doorway
// should let the hall's reverb into the studio.
fn fixture() -> (AcousticsWorld, ZoneLayout) {
    let mut world = AcousticsWorld::new();
    world.add_zone(ReverbZone::new(
        1,
        "Studio",
        -3.0 * Vec3::X,
        6.0,
        8.0,
        0.2,
        0.4,
        0.12,
        0.96,
    ));
    world.add_zone(ReverbZone::new(
        2,
        "Hall",
        3.0 * Vec3::X,
        6.0,
        8.0,
        0.88,
        2.8,
        0.72,
        0.54,
    ));
    let mut layout = ZoneLayout::default();
    for (id, left, right) in [(1, -6.0, 0.0), (2, 0.0, 6.0)] {
        layout.rooms.insert(
            id,
            RoomBox::new(Vec3::new(left, -2.0, -3.0), Vec3::new(right, 2.0, 3.0), 0.0).unwrap(),
        );
    }
    layout.portals.insert(
        7,
        Portal::new(
            [1, 2],
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::new(1.0, 1.5, 2.0),
        )
        .unwrap(),
    );
    (world, layout)
}

#[test]
fn native_spheres_keep_the_engine_falloff_and_ambient_remainder() {
    let (mut world, _) = fixture();
    world.default_reverb = ReverbParams::new(0.1, 0.25, 0.03, 0.95);
    let layout = ZoneLayout::default();
    for x in [-14.0, -10.0, -3.0, 0.0, 2.0, 10.0, 20.0] {
        let p = x * Vec3::X;
        assert_room(layout.target_at(&world, p), world.blend_at(p));
    }
}

#[test]
fn boxes_replace_spheres_and_feather_inwards() {
    let (world, mut layout) = fixture();
    layout.portals.clear();
    let a = world.zone(1).unwrap().params();
    let b = world.zone(2).unwrap().params();
    assert_room(layout.target_at(&world, -Vec3::X), a);
    assert_room(layout.target_at(&world, Vec3::ZERO), b);
    assert_room(
        layout.target_at(&world, Vec3::Y * 2.1),
        world.default_reverb,
    );
    layout.rooms.insert(
        1,
        RoomBox::new(Vec3::splat(-2.0), Vec3::splat(2.0), 1.0).unwrap(),
    );
    assert_room(layout.target_at(&world, Vec3::X), a.lerp(b, 0.5));
    assert_room(
        layout.target_at(&world, -1.5 * Vec3::X),
        world.default_reverb.lerp(a, 0.5),
    );
    layout.rooms.remove(&2);
    assert_room(layout.target_at(&world, -Vec3::X), a.lerp(b, 0.5));
}

#[test]
fn open_door_is_symmetric_monotonic_and_continuous_at_the_threshold() {
    let (world, layout) = fixture();
    let a = world.zone(1).unwrap().params();
    let b = world.zone(2).unwrap().params();
    assert_room(layout.target_at(&world, -2.0 * Vec3::X), a);
    assert_room(layout.target_at(&world, Vec3::ZERO), a.lerp(b, 0.5));
    assert_room(layout.target_at(&world, 2.0 * Vec3::X), b);
    let mut last = a.wet_mix;
    for i in -200..=200 {
        let p = Vec3::X * (i as f32 / 100.0);
        let sample = layout.target_at(&world, p);
        let delta = sample.wet_mix - last;
        assert!(
            (-1e-6..0.005).contains(&delta),
            "x = {}, delta = {delta}",
            p.x
        );
        assert_room(
            sample.lerp(layout.target_at(&world, -p), 0.5),
            a.lerp(b, 0.5),
        );
        last = sample.wet_mix;
    }
}

#[test]
fn closed_partial_and_open_respect_the_doorway_not_the_whole_wall() {
    let (world, mut layout) = fixture();
    let a = world.zone(1).unwrap().params();
    let b = world.zone(2).unwrap().params();
    let p = -Vec3::X;
    let open = a.lerp(b, 0.15625);
    assert_room(layout.target_at(&world, p), open);
    assert_room(layout.target_at(&world, p + Vec3::Z), a);
    assert_room(layout.target_at(&world, p + 1.6 * Vec3::Y), a);
    assert_room(
        layout.target_at(&world, p + 0.9 * Vec3::Z),
        a.lerp(open, 0.5),
    );
    for (amount, expected) in [
        (0.25, 0.25),
        (0.0, 0.0),
        (-1.0, 0.0),
        (1.2, 1.0),
        (f32::NAN, 0.0),
    ] {
        layout.portals.get_mut(&7).unwrap().openness = amount;
        assert_room(layout.target_at(&world, p), a.lerp(open, expected));
    }
}

#[test]
fn rotated_portals_use_local_axes_and_overlap_without_gain() {
    let (mut world, mut layout) = fixture();
    let center = Vec3::new(-1.0, 0.0, 1.0);
    let normal = (Vec3::X + Vec3::Z).normalize();
    let up = Vec3::Y;
    let extents = Vec3::new(0.3, 1.5, 2.0);
    layout.portals.clear();
    layout.portals.insert(
        12,
        Portal::new([1, 2], center, normal, up, extents).unwrap(),
    );
    let a = world.zone(1).unwrap().params();
    let b = world.zone(2).unwrap().params();
    assert_room(
        layout.target_at(&world, center + normal),
        a.lerp(b, 0.84375),
    );
    assert_room(layout.target_at(&world, center + up.cross(normal)), a);

    world.add_zone(ReverbZone::new(
        3,
        "Third",
        Vec3::splat(10.0),
        1.0,
        2.0,
        0.6,
        1.8,
        0.9,
        0.3,
    ));
    layout
        .portals
        .insert(9, Portal::new([1, 3], center, normal, up, extents).unwrap());
    let c = world.zone(3).unwrap().params();
    assert_room(
        layout.target_at(&world, center),
        a.lerp(b.lerp(c, 0.5), 0.5),
    );
}

#[test]
fn live_profile_changes_and_invalid_endpoints_do_not_leave_stale_doors() {
    let (mut world, layout) = fixture();
    let a = world.zone(1).unwrap().params();
    world.zone_mut(2).unwrap().decay_sec = 5.0;
    let b = world.zone(2).unwrap().params();
    assert_room(layout.target_at(&world, Vec3::ZERO), a.lerp(b, 0.5));
    world.zone_mut(2).unwrap().enabled = false;
    assert_room(layout.target_at(&world, -Vec3::X), a);
    assert_room(layout.target_at(&world, Vec3::X), world.default_reverb);
    world.remove_zone(2);
    assert_room(layout.target_at(&world, -Vec3::X), a);
}

#[test]
fn invalid_geometry_is_rejected_and_invalid_profiles_do_not_poison_the_mix() {
    let p = Vec3::ZERO;
    assert!(RoomBox::new(p, -Vec3::ONE, 1.0).is_none());
    assert!(RoomBox::new(p, Vec3::ONE, f32::NAN).is_none());
    assert!(Portal::new([1, 1], p, Vec3::X, Vec3::Y, Vec3::ONE).is_none());
    assert!(Portal::new([1, 2], p, Vec3::Y, Vec3::Y, Vec3::ONE).is_none());
    assert!(Portal::new([1, 2], p, Vec3::X, Vec3::Y, Vec3::ZERO).is_none());
    assert!(Portal::new([1, 2], p, Vec3::NAN, Vec3::Y, Vec3::ONE).is_none());
    let (mut world, layout) = fixture();
    world.default_reverb.wet_mix = f32::NAN;
    world.zone_mut(1).unwrap().dry_mix = f32::NAN;
    assert_room(layout.target_at(&world, -Vec3::X), ReverbParams::default());
    assert_room(layout.target_at(&world, Vec3::NAN), ReverbParams::default());
}

#[test]
fn half_life_is_independent_of_tick_rate_and_reset_snaps() {
    let (world, layout) = fixture();
    let mut one = ListenerBlend::new(0.2);
    let p = Vec3::X * 3.0;
    let a = world.zone(1).unwrap().params();
    let b = world.zone(2).unwrap().params();
    assert_room(one.update(&world, &layout, -p, 0.0).default_reverb, a);
    let mut many = one.clone();
    let mid = one.update(&world, &layout, p, 0.2).default_reverb;
    assert_room(mid, a.lerp(b, 0.5));
    for _ in 0..10 {
        many.update(&world, &layout, p, 0.02);
    }
    for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_room(many.update(&world, &layout, p, dt).default_reverb, mid);
    }
    assert_room(
        many.update(&world, &layout, Vec3::NAN, 1.0).default_reverb,
        mid,
    );
    many.reset();
    assert_room(many.update(&world, &layout, p, 0.0).default_reverb, b);
    many.update(&world, &layout, Vec3::splat(100.0), 4.0);
    assert_eq!(
        many.update(&world, &layout, p, 0.0).default_reverb.wet_mix,
        0.0
    );
}

#[test]
fn closing_a_door_at_a_stationary_listener_also_smooths_the_return() {
    let (world, mut layout) = fixture();
    let p = -0.1 * Vec3::X;
    let mut listener = ListenerBlend::new(0.1);
    let open = listener.update(&world, &layout, p, 0.0).default_reverb;
    layout.portals.get_mut(&7).unwrap().openness = 0.0;
    let a = world.zone(1).unwrap().params();
    assert_room(
        listener.update(&world, &layout, p, 0.1).default_reverb,
        open.lerp(a, 0.5),
    );
    assert_room(
        listener.update(&world, &layout, p, 0.1).default_reverb,
        open.lerp(a, 0.75),
    );
}

#[test]
fn probe_preserves_source_paths_and_custom_cutoffs_for_a_real_box_intersection() {
    let (mut world, layout) = fixture();
    world.min_cutoff_hz = 600.0;
    world.max_cutoff_hz = 16_000.0;
    let mut scene = Scene::default();
    scene.entities.clear();
    let wall = scene.add_cube("Wall", Vec3::new(-1.0, 0.0, -2.0));
    let entity = scene.entities.iter_mut().find(|e| e.id == wall).unwrap();
    entity.box_collider = Some(BoxColliderComponent {
        center: Vec3::ZERO,
        size: Vec3::new(2.0, 3.0, 0.2),
        is_trigger: false,
    });
    let p = -Vec3::X;
    let voices = [(12, p - Vec3::Z * 4.0), (7, p + Vec3::X * 3.0)];
    let mut probe = EnvironmentProbe::default();
    let before = probe.sample(&scene, p, &voices, Some(&world)).clone();
    let mut listener = ListenerBlend::new(0.1);
    let zones = listener.update(&world, &layout, p, 0.1);
    assert_eq!(zones.zones().count(), 0);
    let after = probe.sample(&scene, p, &voices, Some(zones));
    assert_room(after.room, layout.target_at(&world, p));
    assert_ne!(before.room, after.room);
    assert!(after.path(12).unwrap().obstruction > 0.0);
    assert_eq!(after.path(7).unwrap().obstruction, 0.0);
    for id in [12, 7] {
        let old = before.path(id).unwrap();
        let new = after.path(id).unwrap();
        assert_eq!(old.obstruction, new.obstruction);
        assert_eq!(old.cutoff_hz, new.cutoff_hz);
    }
}

fn impulse(openness: f32, bus: AudioBus) -> Vec<[f32; 2]> {
    let (mut world, mut layout) = fixture();
    world.zone_mut(1).unwrap().wet_mix = 0.0;
    layout.portals.get_mut(&7).unwrap().openness = openness;
    let p = -0.1 * Vec3::X;
    let mut listener = ListenerBlend::new(0.0);
    let zones = listener.update(&world, &layout, p, 0.0);
    let mut scene = Scene::default();
    scene.entities.clear();
    let mut probe = EnvironmentProbe::default();
    let mut mixer = AudioMixer::new(48_000);
    mixer.set_listener(MixerListener::new(p, Vec3::X));
    mixer.apply_environment(probe.sample(&scene, p, &[], Some(zones)));
    let mut frames = vec![[0.0; 2]; 12_000];
    mixer.render_frames(&mut frames);
    let params = VoiceParams {
        position: Some(p - Vec3::Z),
        bus,
        ..Default::default()
    };
    let id = mixer.play_voice(vec![0.5], params);
    mixer.apply_environment(probe.sample(&scene, p, &[(id, p - Vec3::Z)], Some(zones)));
    mixer.render_frames(&mut frames);
    frames
}

#[test]
fn portal_changes_the_pcm_tail_of_spatial_sfx_only() {
    let power = |frames: &[[f32; 2]]| {
        frames[1500..]
            .iter()
            .map(|[l, r]| l * l + r * r)
            .sum::<f32>()
    };
    let closed = power(&impulse(0.0, AudioBus::Sfx));
    let partial = power(&impulse(0.5, AudioBus::Sfx));
    let open = power(&impulse(1.0, AudioBus::Sfx));
    assert_eq!(closed, 0.0);
    assert!(
        open > partial && partial > 1e-8,
        "open={open}, partial={partial}"
    );
    for bus in [AudioBus::Music, AudioBus::Ui] {
        assert_eq!(impulse(0.0, bus), impulse(1.0, bus));
    }
}

#[test]
fn a_portal_can_span_an_ambient_gap_between_native_spheres() {
    let (mut world, mut layout) = fixture();
    layout.rooms.clear();
    for id in [1, 2] {
        let zone = world.zone_mut(id).unwrap();
        zone.inner_radius = 2.0;
        zone.outer_radius = 2.5;
    }
    let a = world.zone(1).unwrap().params();
    let b = world.zone(2).unwrap().params();
    assert_room(world.blend_at(Vec3::ZERO), world.default_reverb);
    assert_room(layout.target_at(&world, Vec3::ZERO), a.lerp(b, 0.5));
    for i in -200..=200 {
        let p = Vec3::X * (i as f32 / 100.0);
        let room = layout.target_at(&world, p);
        assert!((a.wet_mix - 1e-6..=b.wet_mix + 1e-6).contains(&room.wet_mix));
    }
    layout.portals.get_mut(&7).unwrap().openness = 0.0;
    assert_room(layout.target_at(&world, Vec3::ZERO), world.default_reverb);
}
