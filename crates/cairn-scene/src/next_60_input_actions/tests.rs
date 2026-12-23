use super::*;
use cairn_base::input_actions::{
    AxisBinding, AxisSource, BindingConflict, InputChord, RebindError,
};
use glam::Vec2;
use serde_json::json;

use Context::{Gameplay, Ui};
use Profile::{Gamepad, KeyboardMouse};

fn keys(names: &[&str]) -> InputSnapshot {
    let mut snapshot = InputSnapshot::new();
    for name in names {
        snapshot.press(InputCode::key(*name));
    }
    snapshot
}

fn key(name: &str) -> InputChord {
    InputChord::single(InputCode::key(name))
}

fn connected() -> GamepadState {
    let mut pad = GamepadState::new();
    pad.connected = true;
    pad
}

fn pad_settings() -> Settings {
    let mut settings = Settings::default();
    settings.select(Gamepad);
    settings
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
}

#[test]
fn keyboard_cancels_opposites_and_jump_is_edge_triggered() {
    let settings = Settings::default();
    let pad = connected();
    let mut router = Router::default();
    let input = keys(&["A", "D", "W", "Space"]);
    let frame = router.sample(&settings, Gameplay, &input, &pad);
    assert_eq!(frame.axis("move_x"), 0.0);
    assert_eq!(frame.axis("move_y"), 1.0);
    assert_eq!(frame.axis("unknown"), 0.0);
    let play = frame.play_input(0.01).unwrap();
    assert!(play.forward && play.jump && !play.left && !play.right && !play.backward);
    let frame = router.sample(&settings, Gameplay, &input, &pad);
    assert!(frame.held("jump") && !frame.play_input(0.01).unwrap().jump);
    let frame = router.sample(&settings, Gameplay, &keys(&["S"]), &pad);
    assert!(frame.just_released("jump") && frame.play_input(0.01).unwrap().backward);
    assert!(
        !router
            .sample(&settings, Gameplay, &keys(&[]), &pad)
            .just_released("jump")
    );
}

#[test]
fn mouse_look_requires_capture_and_preserves_per_frame_pixels() {
    let mut input = keys(&[]);
    input.set_axis(InputCode::mouse_axis("DeltaX"), 43.25);
    input.set_axis(InputCode::mouse_axis("DeltaY"), -4.5);
    input.press(InputCode::mouse_button("Left"));
    let mut router = Router::default();
    let settings = Settings::default();
    let pad = connected();
    let frame = router.sample(&settings, Gameplay, &input, &pad);
    assert!(frame.held("fire"));
    assert_eq!(frame.play_input(0.03).unwrap().look_dx, 0.0);
    input.press(InputCode::mouse_button("Right"));
    let play = router
        .sample(&settings, Gameplay, &input, &pad)
        .play_input(0.01)
        .unwrap();
    assert_eq!((play.look_dx, play.look_dy), (43.25, -4.5));
    input.set_axis(InputCode::mouse_axis("DeltaY"), f32::NAN);
    let play = router
        .sample(&settings, Gameplay, &input, &pad)
        .play_input(f32::NAN)
        .unwrap();
    assert_eq!((play.look_dy, play.dt), (0.0, 0.0));
}

#[test]
fn opening_ui_blocks_the_pause_button_until_release_but_keeps_fresh_presses() {
    let mut router = Router::default();
    let settings = Settings::default();
    let pad = connected();
    assert!(
        router
            .sample(&settings, Gameplay, &keys(&["Escape"]), &pad)
            .just_pressed("pause")
    );
    let frame = router.sample(
        &settings,
        Ui,
        &keys(&["Escape", "Enter", "W", "ArrowUp"]),
        &pad,
    );
    assert!(frame.just_pressed("confirm"));
    assert!(!frame.held("cancel") && !frame.just_released("pause"));
    assert_eq!((frame.axis("move_y"), frame.axis("nav_y")), (0.0, 1.0));
    assert!(frame.play_input(0.02).is_none());
    assert!(
        !router
            .sample(&settings, Ui, &keys(&["Escape"]), &pad)
            .held("cancel")
    );
    router.sample(&settings, Ui, &keys(&[]), &pad);
    assert!(
        router
            .sample(&settings, Ui, &keys(&["Escape"]), &pad)
            .just_pressed("cancel")
    );
    assert!(
        !router
            .sample(&settings, Gameplay, &keys(&["Escape"]), &pad)
            .held("pause")
    );
}

#[test]
fn alternative_ui_bindings_share_one_edge() {
    let settings = Settings::default();
    let pad = connected();
    let mut router = Router::default();
    router.sample(&settings, Ui, &keys(&["Enter"]), &pad);
    let mut mouse = keys(&[]);
    mouse.press(InputCode::mouse_button("Left"));
    let frame = router.sample(&settings, Ui, &mouse, &pad);
    assert!(
        frame.held("confirm") && !frame.just_pressed("confirm") && !frame.just_released("confirm")
    );
}

#[test]
fn gamepad_context_and_profile_switches_do_not_replay_held_buttons() {
    let mut router = Router::default();
    let mut settings = Settings::default();
    let mut pad = connected();
    pad.set_button(GamepadButton::South, true);
    let input = keys(&["W"]);
    assert!(
        !router
            .sample(&settings, Gameplay, &input, &pad)
            .held("jump")
    );
    settings.select(Gamepad);
    let frame = router.sample(&settings, Gameplay, &input, &pad);
    assert!(!frame.held("jump"));
    assert_eq!(frame.axis("move_y"), 0.0);
    pad.set_button(GamepadButton::South, false);
    router.sample(&settings, Gameplay, &input, &pad);
    pad.set_button(GamepadButton::South, true);
    assert!(
        router
            .sample(&settings, Gameplay, &input, &pad)
            .just_pressed("jump")
    );
    pad.set_button(GamepadButton::DPadLeft, true);
    let ui = router.sample(&settings, Ui, &input, &pad);
    assert_eq!(ui.axis("nav_x"), -1.0);
    assert!(!ui.held("confirm"));
    pad.set_button(GamepadButton::South, false);
    router.sample(&settings, Ui, &input, &pad);
    pad.set_button(GamepadButton::South, true);
    assert!(
        router
            .sample(&settings, Ui, &input, &pad)
            .just_pressed("confirm")
    );
}

#[test]
fn radial_filter_runs_once_preserves_direction_and_saturates() {
    let mut settings = pad_settings();
    settings
        .set_stick(DeadzoneConfig::new(0.2, 0.8, 2.0))
        .unwrap();
    let mut pad = connected();
    pad.deadzone = DeadzoneConfig::new(0.9, 1.0, 1.0);
    let mut router = Router::default();
    for (raw, expected) in [
        (Vec2::new(0.10, 0.10), Vec2::ZERO),
        (Vec2::new(0.2, 0.0), Vec2::ZERO),
        (Vec2::new(0.3, 0.4), Vec2::new(0.15, 0.20)),
        (Vec2::new(-0.6, 0.8), Vec2::new(-0.6, 0.8)),
        (Vec2::new(f32::NAN, 0.8), Vec2::ZERO),
    ] {
        pad.left_stick_raw = raw;
        let frame = router.sample(&settings, Gameplay, &keys(&[]), &pad);
        near(frame.axis("move_x"), expected.x);
        near(frame.axis("move_y"), expected.y);
    }
}

#[test]
fn stick_look_uses_elapsed_time_and_disconnection_zeros_stale_input() {
    let settings = pad_settings();
    let mut router = Router::default();
    let mut pad = connected();
    pad.set_right_stick(Vec2::Y);
    pad.set_left_stick(Vec2::NEG_X);
    pad.set_right_trigger(0.5);
    let frame = router.sample(&settings, Gameplay, &keys(&[]), &pad);
    assert!(frame.held("fire"));
    let play = frame.play_input(0.01).unwrap();
    assert!(play.left);
    near(play.look_dy, -6.0);
    near(frame.play_input(0.02).unwrap().look_dy, -12.0);
    pad.connected = false;
    let frame = router.sample(&settings, Gameplay, &keys(&[]), &pad);
    assert!(frame.just_released("fire"));
    assert_eq!((frame.axis("move_x"), frame.axis("look_y")), (0.0, 0.0));
}

#[test]
fn all_standard_buttons_have_distinct_persistent_codes() {
    let mut pad = connected();
    for button in GamepadButton::ALL {
        pad.set_button(button, true);
    }
    let snapshot = pad_snapshot(&pad, DeadzoneConfig::default());
    assert_eq!(snapshot.pressed_codes().len(), GamepadButton::ALL.len());
    for button in GamepadButton::ALL {
        assert!(snapshot.is_pressed(&InputCode::gamepad_button(format!("{button:?}"))));
    }
}

#[test]
fn native_conflict_is_inspectable_and_does_not_commit_partial_changes() {
    let mut settings = Settings::default();
    let before = settings.clone();
    let err = settings
        .edit(KeyboardMouse, Gameplay, |map| {
            map.rebind_action("pause", key("P"))?;
            map.rebind_action("jump", key("W"))
        })
        .unwrap_err();
    let RebindError::Conflict(conflicts) = err.downcast_ref::<RebindError>().unwrap() else {
        panic!("expected composite conflict")
    };
    assert!(
        matches!(conflicts.as_slice(), [BindingConflict::CompositeAxis { axis, .. }] if axis == "move_y")
    );
    assert_eq!(settings, before);
    let err = settings
        .edit(KeyboardMouse, Gameplay, |map| {
            map.rebind_action("jump", key("Escape"))
        })
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<RebindError>(),
        Some(RebindError::Conflict(_))
    ));
    settings
        .edit(KeyboardMouse, Ui, |map| {
            map.rebind_action("confirm", key("Space"))
        })
        .unwrap();
    assert_eq!(
        settings.map(KeyboardMouse, Gameplay),
        before.map(KeyboardMouse, Gameplay)
    );
}

#[test]
fn unchecked_edits_cannot_introduce_duplicates_or_wrong_devices() {
    let mut settings = Settings::default();
    let before = settings.clone();
    assert!(
        settings
            .edit(KeyboardMouse, Gameplay, |map| map
                .bind_action("other", key("Space")))
            .is_err()
    );
    assert!(
        settings
            .edit(Gamepad, Ui, |map| map.bind_action("other", key("Space")))
            .is_err()
    );
    assert!(
        settings
            .edit(Gamepad, Ui, |map| map.bind_action(
                "other",
                InputChord::single(InputCode::gamepad_button("Bogus"))
            ))
            .is_err()
    );
    assert!(
        settings
            .edit(Gamepad, Gameplay, |map| {
                map.bind_axis(
                    "other",
                    AxisBinding::new(vec![AxisSource::analog(InputCode::gamepad_axis("RightY"))]),
                );
                Ok(())
            })
            .is_err()
    );
    assert!(
        settings
            .edit(KeyboardMouse, Gameplay, |map| {
                map.bind_axis(
                    "move_x",
                    AxisBinding::new(vec![AxisSource::composite(key("A"), key("A"))]),
                );
                Ok(())
            })
            .is_err()
    );
    assert_eq!(settings, before);
}

#[test]
fn binding_chords_keep_native_specificity() {
    let mut settings = Settings::default();
    settings
        .edit(KeyboardMouse, Gameplay, |map| {
            map.bind_action(
                "high_jump",
                InputChord::new([InputCode::key("Space"), InputCode::key("ShiftLeft")]),
            )
        })
        .unwrap();
    let mut router = Router::default();
    let frame = router.sample(
        &settings,
        Gameplay,
        &keys(&["Space", "ShiftLeft"]),
        &connected(),
    );
    assert!(frame.just_pressed("high_jump") && !frame.held("jump"));
}

#[test]
fn invalid_dead_zones_fail_without_changing_preferences() {
    let mut settings = pad_settings();
    let before = settings.clone();
    for config in [
        DeadzoneConfig::new(-0.1, 0.9, 1.0),
        DeadzoneConfig::new(0.9, 0.9, 1.0),
        DeadzoneConfig::new(0.1, 1.1, 1.0),
        DeadzoneConfig::new(f32::NAN, 1.0, 1.0),
        DeadzoneConfig::new(0.1, 1.0, f32::INFINITY),
        DeadzoneConfig::new(0.1, 1.0, 0.0),
    ] {
        assert!(settings.set_stick(config).is_err());
    }
    assert_eq!(settings, before);
}

#[test]
fn file_roundtrip_keeps_both_profiles_replaces_atomically_and_preserves_corruption() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("cairn_input_60_{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("bindings.json");
    let mut settings = Settings::load_or_default(&path).unwrap();
    assert!(!path.exists());
    assert_eq!(settings, Settings::default());
    settings.save(&path).unwrap();
    settings.select(Gamepad);
    settings
        .set_stick(DeadzoneConfig::new(0.23, 0.97, 1.3))
        .unwrap();
    settings
        .edit(KeyboardMouse, Gameplay, |map| {
            map.rebind_action("jump", key("J"))
        })
        .unwrap();
    settings
        .edit(Gamepad, Ui, |map| {
            map.rebind_action(
                "confirm",
                InputChord::single(InputCode::gamepad_button("West")),
            )
        })
        .unwrap();
    settings.save(&path).unwrap();
    let loaded = Settings::load_or_default(&path).unwrap();
    assert_eq!(loaded, settings);
    assert_eq!(loaded.to_json().unwrap(), fs::read(&path).unwrap());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let mut pad = connected();
    pad.set_button(GamepadButton::West, true);
    assert!(
        Router::default()
            .sample(&loaded, Ui, &keys(&[]), &pad)
            .held("confirm")
    );
    fs::write(&path, b"{broken").unwrap();
    assert!(Settings::load_or_default(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{broken");
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn deserialization_enforces_the_same_invariants_as_live_edits() {
    let bytes = Settings::default().to_json().unwrap();
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let chord = "/keyboard_mouse/gameplay/actions/jump/0/chord/codes";
    for (pointer, value) in [
        ("/version", json!(2)),
        ("/active", json!("unknown")),
        ("/stick/inner", json!(1.0)),
        ("/gamepad/ui/axes/nav_x/deadzone", json!(-0.1)),
        (chord, json!([])),
        (chord, json!([InputCode::key("Escape")])),
        (chord, json!([InputCode::key("Z"), InputCode::key("A")])),
        (chord, json!([InputCode::key("J"), InputCode::key("J")])),
        (chord, json!([InputCode::gamepad_button("South")])),
        (chord, json!([InputCode::mouse_axis("DeltaX")])),
    ] {
        let mut invalid = document.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        assert!(
            Settings::from_json(&serde_json::to_vec(&invalid).unwrap()).is_err(),
            "accepted {pointer}"
        );
    }
    let mut oversized = bytes;
    oversized.resize(256 * 1024 + 1, b' ');
    assert!(Settings::from_json(&oversized).is_err());
}

#[test]
fn configurable_trigger_axis_rescales_after_deadzone_and_clamps() {
    let mut settings = pad_settings();
    settings
        .edit(Gamepad, Gameplay, |map| {
            let source = AxisSource::analog(InputCode::gamepad_axis("LeftTrigger"));
            map.bind_axis("brake", AxisBinding::new(vec![source]).with_deadzone(0.2));
            Ok(())
        })
        .unwrap();
    let mut pad = connected();
    let mut router = Router::default();
    for (raw, expected) in [(0.1, 0.0), (0.6, 0.5), (2.0, 1.0), (f32::INFINITY, 0.0)] {
        pad.left_trigger = raw;
        near(
            router
                .sample(&settings, Gameplay, &keys(&[]), &pad)
                .axis("brake"),
            expected,
        );
    }
}

#[test]
fn synthetic_trigger_buttons_share_the_physical_analog_control() {
    let mut settings = pad_settings();
    let before = settings.clone();
    let err = settings
        .edit(Gamepad, Gameplay, |map| {
            let throttle = AxisSource::analog(InputCode::gamepad_axis("RightTrigger"));
            map.bind_axis("throttle", AxisBinding::new(vec![throttle]));
            Ok(())
        })
        .unwrap_err();
    assert!(err.to_string().contains("fire") && err.to_string().contains("throttle"));
    assert_eq!(settings, before);
    settings
        .edit(Gamepad, Gameplay, |map| {
            map.unbind_action("fire");
            let throttle = AxisSource::analog(InputCode::gamepad_axis("RightTrigger"));
            map.bind_axis("throttle", AxisBinding::new(vec![throttle]));
            Ok(())
        })
        .unwrap();
    let mut pad = connected();
    pad.set_right_trigger(0.7);
    let mut router = Router::default();
    let frame = router.sample(&settings, Gameplay, &keys(&[]), &pad);
    near(frame.axis("throttle"), 0.7);
    assert!(!frame.held("fire"));
}

#[test]
fn remap_gamepad_axis_checks_conflict_and_survives_reload() {
    let mut settings = pad_settings();
    let err = settings
        .edit(Gamepad, Gameplay, |map| {
            map.rebind_axis_source(
                "move_x",
                0,
                AxisSource::analog(InputCode::gamepad_axis("RightY")),
            )
        })
        .unwrap_err();
    assert!(
        matches!(err.downcast_ref::<RebindError>(), Some(RebindError::Conflict(conflicts))
        if matches!(&conflicts[..], [BindingConflict::AnalogAxis {axis, ..}] if axis == "look_y"))
    );
    settings
        .edit(Gamepad, Gameplay, |map| {
            map.rebind_axis_source(
                "move_x",
                0,
                AxisSource::analog(InputCode::gamepad_axis("LeftTrigger")),
            )
        })
        .unwrap();
    let settings = Settings::from_json(&settings.to_json().unwrap()).unwrap();
    let mut pad = connected();
    pad.set_left_trigger(0.6);
    pad.set_left_stick(Vec2::NEG_X);
    near(
        Router::default()
            .sample(&settings, Gameplay, &keys(&[]), &pad)
            .axis("move_x"),
        0.6,
    );
}
