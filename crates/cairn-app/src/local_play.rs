//! Local Player lifecycle, used unchanged by windowed and headless simulation.
//! Adds project settings and trusted C# scripts to the runtime shared with the editor.
use super::managed_play::ManagedPlay;
use anyhow::Result;
use cairn_play::play_runtime::{PlayRuntime, clamp_dt, wants_cursor_capture};
use cairn_scene::{FlyCamera, PlayEvent, PlayInput, Scene};
use cairn_tools::project_settings::ProjectSettings;
use glam::Vec3;
use std::{collections::HashSet, path::Path};

pub(super) struct LocalPlay {
    runtime: PlayRuntime,
    managed: Option<ManagedPlay>,
    elapsed: f32,
    settings: ProjectSettings,
}
impl LocalPlay {
    pub(super) fn begin(
        scene: &Scene,
        root: &Path,
        settings: &ProjectSettings,
        trust: bool,
    ) -> Result<Self> {
        let driver = cairn_gameplay::walk_policy::step;
        Ok(Self {
            runtime: PlayRuntime::begin(scene, root, settings.physics.gravity.into(), driver)?,
            managed: ManagedPlay::begin(scene, root, trust)?,
            elapsed: 0.,
            settings: settings.clone(),
        })
    }
    pub(super) fn randomize(&mut self) {
        self.runtime.randomize();
    }
    /// `keys` holds names from [`cairn_play::play_runtime::key_name`].
    pub(super) fn step(
        &mut self,
        scene: &mut Scene,
        mut input: PlayInput,
        keys: &HashSet<String>,
    ) -> Result<Vec<PlayEvent>> {
        input.dt = clamp_dt(input.dt);
        self.elapsed += input.dt;
        // Match editor: scripts update first, before timelines, movement and simulation.
        if let Some(scripts) = &mut self.managed {
            scripts.tick(scene, input, self.elapsed)?;
        }
        let physics = &self.settings.physics;
        let steps = |remainder: &mut f64, dt| physics.steps(remainder, dt);
        let frame = self.runtime.step(scene, input, keys, physics.dt(), steps)?;
        for line in frame.said {
            log::info!("{line}");
        }
        Ok(frame.events)
    }
    pub(super) fn sync_camera(&self, scene: &Scene, camera: &mut FlyCamera) -> bool {
        self.runtime.sync_camera(scene, camera)
    }
    pub(super) fn wants_cursor_capture(&self, scene: &Scene) -> bool {
        wants_cursor_capture(scene, self.runtime.player_id())
    }
    pub(super) fn player_id(&self) -> Option<u64> {
        self.runtime.player_id()
    }
    pub(super) fn player_hp(&self, scene: &Scene) -> Option<(f32, f32)> {
        self.runtime.player_hp(scene)
    }
    pub(super) fn checkpoint_active(&self) -> bool {
        self.runtime.checkpoint_active()
    }
    pub(super) fn velocity(&self, id: u64) -> Vec3 {
        self.runtime.velocity(id)
    }
    pub(super) fn articulation_report(&self, scene: &Scene) -> Option<serde_json::Value> {
        self.runtime.articulation_report(scene)
    }
    pub(super) fn managed_report(&self, scene: &Scene) -> Option<serde_json::Value> {
        self.managed.as_ref().map(|m| m.report(scene))
    }
}
