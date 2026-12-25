//! Shared continuous Play and paused single-frame advancement.
use super::{EditorState, LogLevel, PlayEvent, PlaySession, script_workbench};
use cairn_dynamics::PhysicsWorld;
use cairn_scene::PlayInput;

pub(super) fn reset_physics(world: &mut PhysicsWorld, accumulator: &mut f64) {
    world.clear();
    *accumulator = 0.0;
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
    let dt = input.dt;
    s.play_elapsed += dt;
    script_workbench::tick(s, input);
    if s.play_session.is_none() {
        s.play_session = Some(PlaySession::begin_with_walk_driver(
            &s.scene, cairn_gameplay::walk_policy::step,
        ));
    }
    let (events, hp_text) = {
        let session = s.play_session.as_mut().expect("active Play Session");
        [input.look_dx, input.look_dy] = s
            .project_settings
            .current
            .input
            .scaled([input.look_dx, input.look_dy]);
        let events = session.step(&mut s.scene, input);
        let hp_text = session
            .player_hp(&s.scene)
            .map(|(hp, max)| format!("  HP {hp:.0}/{max:.0}"))
            .unwrap_or_default();
        (events, hp_text)
    };
    for event in events {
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
    s.play_hp_text = hp_text;
    let phys_start = std::time::Instant::now();
    let settings = &mut s.project_settings;
    let physics = &settings.current.physics;
    if single {
        s.physics.step(&mut s.scene, physics.dt());
    } else if settings.fixed_clock {
        for _ in 0..physics.steps(&mut settings.remainder, dt) {
            s.physics.step(&mut s.scene, physics.dt());
        }
    } else {
        s.physics.step(&mut s.scene, dt);
    }
    s.profiler.record("Physics", phys_start.elapsed());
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
    fn reset_removes_stale_body_velocity_and_remainder_without_changing_gravity() {
        let mut world = PhysicsWorld::new();
        world.gravity = glam::Vec3::new(1.0, 2.0, 3.0);
        world.set_velocity(7, glam::Vec3::splat(21.0));
        let mut remainder = 0.009;
        reset_physics(&mut world, &mut remainder);
        assert_eq!(world.velocity(7), glam::Vec3::ZERO);
        assert_eq!(remainder, 0.0);
        assert_eq!(world.gravity, glam::Vec3::new(1.0, 2.0, 3.0));
    }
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
