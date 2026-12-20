//! Deterministic recorder for play-mode [`PlayInput`] frames.
//!
//! [`PlayReplay::replay`] clones the starting scene, begins a [`PlaySession`],
//! and applies every recorded input in order. The same tape on the same scene
//! yields the same final scene.

use crate::play_session::{PlayInput, PlaySession};
use crate::scene::Scene;

/// Ordered tape of [`PlayInput`] ticks captured during play.
#[derive(Debug, Clone, Default)]
pub struct PlayReplay {
    frames: Vec<PlayInput>,
}

impl PlayReplay {
    /// Empty tape.
    #[must_use]
    pub fn new() -> Self {
        Self { frames: Vec::new() }
    }

    /// Recorded inputs, in the order they were appended.
    #[must_use]
    pub fn frames(&self) -> &[PlayInput] {
        &self.frames
    }

    /// Number of recorded frames.
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// `true` when no frames have been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Appends one play-mode tick to the tape.
    pub fn append(&mut self, input: PlayInput) {
        self.frames.push(input);
    }

    /// Clones `scene`, starts play, and steps every recorded input.
    ///
    /// The input scene is left unchanged. The returned scene is the state
    /// after the last frame (or a clone of `scene` when the tape is empty).
    #[must_use]
    pub fn replay(&self, scene: &Scene) -> Scene {
        let mut scene = scene.clone();
        let mut session = PlaySession::begin(&scene);
        for input in &self.frames {
            session.step(&mut scene, *input);
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Scene;

    fn bare_scene() -> Scene {
        let mut scene = Scene::default_demo();
        for id in [1u64, 2, 3, 4, 5, 7] {
            scene.delete_entity_recursive(id);
        }
        scene
    }

    fn player_position(scene: &Scene) -> glam::Vec3 {
        let id = scene
            .entities
            .iter()
            .find(|entity| {
                entity
                    .camera_component
                    .as_ref()
                    .is_some_and(|camera| camera.is_main)
            })
            .map(|entity| entity.id)
            .expect("main camera player");
        scene.world_position(id)
    }

    fn forward_step() -> PlayInput {
        PlayInput {
            forward: true,
            dt: 1.0 / 60.0,
            ..PlayInput::default()
        }
    }

    #[test]
    fn replay_matches_across_two_runs() {
        let start = bare_scene();
        let origin = player_position(&start);

        let mut tape = PlayReplay::new();
        for _ in 0..8 {
            tape.append(forward_step());
        }
        assert_eq!(tape.len(), 8);

        let first = tape.replay(&start);
        let second = tape.replay(&start);
        let first_pos = player_position(&first);
        let second_pos = player_position(&second);

        assert_eq!(first_pos, second_pos);
        assert!(
            first_pos.x > origin.x + 0.1,
            "expected forward motion, origin {origin:?} replay {first_pos:?}"
        );
        assert_eq!(player_position(&start), origin);
    }
}
