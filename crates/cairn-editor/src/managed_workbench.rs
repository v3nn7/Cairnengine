//! Scene-side adapter for explicitly trusted C# behaviours. Rust slots remain independent.
use super::super::LogLevel;
use cairn_play::script_play::{ScriptNote, ScriptPlay, ScriptTick};
use cairn_scene::Scene;
use std::path::Path;

#[derive(Default)]
pub(super) struct ManagedWorkbench(ScriptPlay);

impl ManagedWorkbench {
    pub(super) fn stop(&mut self) {
        self.0.stop();
    }
    pub(super) fn status(&self) -> String {
        format!(
            "{}/{} C# groups active (successful reload resets private fields)",
            self.0
                .groups()
                .filter(|(_, generation, _)| *generation > 0)
                .count(),
            self.0.groups().count()
        )
    }
    pub(super) fn force_poll(&mut self) {
        self.0.force_poll();
    }
    pub(super) fn tick(
        &mut self,
        root: &Path,
        scene: &mut Scene,
        dt: f32,
        elapsed: f32,
        input: u32,
        (hot_reload, poll_ms): (bool, u32),
    ) -> Vec<(LogLevel, String)> {
        // Called only after the Code workspace trust checkbox.
        let tick = ScriptTick {
            root,
            dt,
            elapsed,
            input,
            hot_reload,
            poll_seconds: poll_ms.clamp(50, 60000) as f32 / 1000.,
        };
        let notes = self.0.tick(scene, &tick).into_iter();
        notes
            .map(|note| match note {
                ScriptNote::Info(m) => (LogLevel::Ok, m),
                ScriptNote::Warn(m) | ScriptNote::Failed(m) => (LogLevel::Warn, m),
            })
            .collect()
    }
}
