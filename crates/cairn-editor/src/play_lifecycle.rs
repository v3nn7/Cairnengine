//! Shared continuous Play and paused single-frame advancement.
use super::{EditorState, LogLevel, PlayEvent, play_view, script_workbench};
use anyhow::Result;
use cairn_play::play_runtime::{PlayRuntime, clamp_dt, key_name};
use cairn_scene::{FlyCamera, PlayInput};
use std::{collections::HashSet, path::Path};

/// Starts the runtime the Player uses, so authored errors show up here first.
pub(super) fn begin(s: &EditorState) -> Result<PlayRuntime> {
    let root = s.project.as_ref().map_or(Path::new("."), |p| &p.root_dir);
    let gravity = s.project_settings.current.physics.gravity.into();
    let mut play = PlayRuntime::begin(&s.scene, root, gravity, cairn_gameplay::walk_policy::step)?;
    play.randomize();
    Ok(play)
}
/// Copies the player's view, or returns false when the scene has no main camera.
pub(super) fn sync_camera(s: &mut EditorState) -> bool {
    let play = s.play.as_ref();
    play.is_some_and(|p| p.sync_camera(&s.scene, &mut s.camera))
}
/// What the Player shows at first without a main camera.
pub(super) fn default_view() -> FlyCamera {
    FlyCamera::default()
}

fn step_dt(playing: bool, paused: bool, tick: f32) -> Option<f32> {
    (playing && paused).then_some(tick)
}

/// Only a paused Play session can consume Step, and it advances the same code as
/// continuous Play, with exactly one configured rigid-body tick and neutral input.
pub(super) fn step_paused(s: &mut EditorState) {
    if let Some(dt) = step_dt(
        s.is_playing,
        s.is_paused,
        s.project_settings.current.physics.dt(),
    ) {
        tick(
            s,
            PlayInput {
                dt,
                ..Default::default()
            },
            true,
        );
        s.log(
            LogLevel::Info,
            "Stepped one complete Play frame (still paused).",
        );
    }
}
pub(super) fn tick(s: &mut EditorState, mut input: PlayInput, single: bool) {
    input.dt = clamp_dt(input.dt);
    s.play_elapsed += input.dt;
    script_workbench::tick(s, input);
    let Some(play) = &mut s.play else { return };
    [input.look_dx, input.look_dy] = s
        .project_settings
        .current
        .input
        .scaled([input.look_dx, input.look_dy]);
    let start = std::time::Instant::now();
    // A single step stays neutral, whatever is held on the keyboard.
    let keys: HashSet<String> = if single || !s.capture.accept_keyboard() {
        HashSet::new()
    } else {
        s.pressed_keys.iter().map(key_name).collect()
    };
    let physics = &s.project_settings.current.physics;
    let ticks = |remainder: &mut f64, dt| {
        if single {
            1
        } else {
            physics.steps(remainder, dt)
        }
    };
    let frame = match play.step(&mut s.scene, input, &keys, physics.dt(), ticks) {
        Ok(frame) => frame,
        Err(e) => {
            s.log(LogLevel::Warn, format!("Play stopped: {e:#}"));
            s.exit_play_mode();
            return;
        }
    };
    s.play_hp_text = play
        .player_hp(&s.scene)
        .map(|(hp, max)| format!("  HP {hp:.0}/{max:.0}"))
        .unwrap_or_default();
    s.profiler.record("Physics", start.elapsed());
    for line in frame.said {
        s.log(LogLevel::Info, line);
    }
    for event in frame.events {
        match event {
            PlayEvent::Checkpoint { name } => {
                s.log(LogLevel::Ok, format!("Checkpoint '{name}' activated."))
            }
            PlayEvent::Respawned { hp } => {
                s.log(LogLevel::Warn, format!("Respawned at {hp:.0} HP."))
            }
            PlayEvent::Spawned { count } => s.log(
                LogLevel::Info,
                format!("Spawner emitted {count} entity(s)."),
            ),
        }
    }
}
/// Pausing gives the mouse back to the editor.
pub(super) fn set_paused(s: &mut EditorState, paused: bool) {
    s.is_paused = paused;
    if paused {
        play_view::release(s);
    }
}
/// Screenshots use an offscreen target; an actual minimized/zero-sized native
/// surface must not trigger GPU geometry/GUI work or advance simulation.
pub(super) fn can_render(width: u32, height: u32, minimized: bool, screenshot: bool) -> bool {
    screenshot || (!minimized && width > 0 && height > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paused_step_requires_active_play_and_uses_configured_tick() {
        for (playing, paused) in [(false, false), (false, true), (true, false)] {
            assert_eq!(step_dt(playing, paused, 0.02), None);
        }
        assert_eq!(step_dt(true, true, 0.02), Some(0.02));
    }
    #[test]
    fn minimized_surface_skips_render_but_not_explicit_hidden_screenshot() {
        assert!(!can_render(0, 720, false, false));
        assert!(!can_render(1280, 0, false, false));
        assert!(!can_render(1280, 720, true, false));
        assert!(can_render(0, 0, true, true));
        assert!(can_render(1280, 720, false, false));
    }
}
