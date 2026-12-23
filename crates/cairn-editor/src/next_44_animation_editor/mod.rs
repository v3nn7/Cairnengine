//! Timeline tab for local scene transforms and mapped skin nodes.
//! The scene owns the clip. A preview never owns an undo entry or touches authored transforms.
mod edit;
mod panel;
mod sheet;

#[cfg(test)]
mod tests;

use cairn_scene::{Scene, Timeline};
use edit::{Channel, Edit, Lane};
use std::borrow::Cow;

#[derive(Default)]
pub(super) struct AnimationEditor {
    time: f32,
    playing: bool,
    preview: bool,
    node: Option<u64>,
    last_selection: Option<u64>,
    channel: Channel,
    gesture: Option<Gesture>,
    draft: Option<[f32; 3]>,
    duration_draft: Option<f32>,
    fps_index: usize,
    free_time: bool,
    message: Option<String>,
}

#[derive(Clone, Copy)]
enum Gesture {
    Scrub,
    Move { lane: Lane, from: f32, anchor: f32 },
}

/// Dispatch once after the RimGui borrow ends, in the same frame as show().
#[derive(Default)]
pub(super) enum Action {
    #[default]
    None,
    Commit(Timeline),
    Undo,
    Redo,
}

impl Action {
    pub(super) fn apply(self, state: &mut super::EditorState) {
        if state.is_playing {
            return;
        }
        match self {
            Self::None => {}
            Self::Commit(clip) => {
                state.push_undo();
                state.scene.play_timeline = Some(clip);
            }
            Self::Undo => state.undo(),
            Self::Redo => state.redo(),
        }
    }
}

impl AnimationEditor {
    const RATES: [u32; 5] = [30, 60, 120, 24, 25];

    fn fps(&self) -> u32 {
        Self::RATES[self.fps_index]
    }

    /// Clear incomplete gestures after external history changes.
    pub(super) fn cancel_edit(&mut self) {
        if let Some(Gesture::Move { from, .. }) = self.gesture.take() {
            self.time = from;
        }
        self.playing = false;
        self.draft = None;
        self.duration_draft = None;
        self.message = None;
    }

    /// Leave the authored scene visible while another tab owns the viewport.
    pub(super) fn close(&mut self) {
        self.cancel_edit();
        self.preview = false;
    }

    fn seek(&mut self, t: f32, duration: f32, snap: bool) {
        if !t.is_finite() || !duration.is_finite() || duration <= 0.0 {
            return;
        }
        self.playing = false;
        self.preview = true;
        self.draft = None;
        self.message = None;
        self.time = if snap && !self.free_time && t > 0.0 && t < duration {
            // Round in the same precision as imported key times (0.35f32 * 30 = 10.5).
            let fps = self.fps() as f32;
            let frame = t * fps;
            if frame.is_finite() {
                frame.round() / fps
            } else {
                t
            }
        } else {
            t
        }
        .clamp(0.0, duration);
    }

    /// Move to the adjacent frame boundary even for off-grid imported keys.
    fn step(&mut self, duration: f32, forward: bool) {
        let fps = f64::from(self.fps());
        let f = f64::from(self.time) * fps;
        let rounded = f.round();
        let f = if (rounded / fps) as f32 == self.time {
            rounded
        } else {
            f
        };
        let frame = if forward {
            f.floor() + 1.0
        } else {
            f.ceil() - 1.0
        };
        self.seek((frame / fps) as f32, duration, false);
    }

    /// Advance once per editor frame. Do not advance this clock in Play Mode.
    pub(super) fn advance(&mut self, clip: Option<&Timeline>, dt: f32) {
        // The empty tab can run its clock without creating a saved clip.
        let empty = Timeline::default();
        let clip = clip.unwrap_or(&empty);
        if !clip.duration.is_finite() || clip.duration <= 0.0 {
            self.preview = false;
            self.playing = false;
            return;
        }
        self.time = self.time.min(clip.duration);
        if !self.playing {
            return;
        }
        // Reuse runtime clock semantics without copying curves or writing saved playback fields.
        let mut clock = Timeline {
            duration: clip.duration,
            current_time: self.time,
            looping: clip.looping,
            playing: true,
            ..Timeline::default()
        };
        clock.advance(dt);
        self.time = clock.current_time;
        self.playing = clock.playing;
    }

    /// Feed this exact time to a SkinSampler bound to scene.play_timeline.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Timeline preview sampling awaits viewport integration"
        )
    )]
    pub(super) fn preview_time(&self) -> Option<f32> {
        self.preview.then_some(self.time)
    }

    /// Use for the viewport only. Missing channels always start from the authored local pose.
    pub(super) fn preview_scene<'s>(&self, scene: &'s Scene) -> Cow<'s, Scene> {
        if !self.preview || scene.play_timeline.is_none() {
            return Cow::Borrowed(scene);
        }
        let mut copy = scene.clone();
        if let Some(clip) = &mut copy.play_timeline {
            clip.current_time = self.time.min(clip.duration);
            clip.playing = false;
            clip.apply_to_entities(&mut copy.entities);
        }
        Cow::Owned(copy)
    }

    fn prepare(&mut self, clip: &Timeline, edit: Edit) -> Action {
        self.message = None;
        match edit.prepare(clip) {
            Ok(Some(next)) => {
                self.playing = false;
                self.time = self.time.min(next.duration);
                self.draft = None;
                if matches!(edit, Edit::Set(..) | Edit::Move(..) | Edit::Delete(..)) {
                    self.preview = true;
                }
                Action::Commit(next)
            }
            Ok(None) => {
                self.draft = None;
                Action::None
            }
            Err(message) => {
                if let Edit::Move(_, from, _) = edit {
                    self.time = from;
                }
                self.message = Some(message);
                Action::None
            }
        }
    }
}
