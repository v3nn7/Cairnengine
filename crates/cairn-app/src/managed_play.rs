//! Explicitly trusted managed script execution for the local standalone Player.
//! Uses the same `ScriptPlay` runner as editor Code.
use anyhow::{Context, Result, bail};
use cairn_dynamics::script_play::{ScriptNote, ScriptPlay, ScriptTick, script_name};
use cairn_scene::{PlayInput, Scene};
use cairn_script_core::managed::{
    INPUT_BACK, INPUT_FORWARD, INPUT_JUMP, INPUT_LEFT, INPUT_RIGHT,
};
use std::path::{Path, PathBuf};

const POLL_SECONDS: f32 = 0.25;

pub(super) struct ManagedPlay {
    root: PathBuf,
    scripts: ScriptPlay,
}
fn input_mask(input: PlayInput) -> u32 {
    [
        (input.forward, INPUT_FORWARD),
        (input.backward, INPUT_BACK),
        (input.left, INPUT_LEFT),
        (input.right, INPUT_RIGHT),
        (input.jump, INPUT_JUMP),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(0, |bits, (_, bit)| bits | bit)
}
impl ManagedPlay {
    pub(super) fn begin(scene: &Scene, root: &Path, trust: bool) -> Result<Option<Self>> {
        let any = scene.entities.iter().any(|e| script_name(e).is_some());
        if !trust {
            if any {
                log::warn!(
                    "C# scripts disabled; open a trusted project with --trust-project-scripts to execute them."
                );
            }
            return Ok(None);
        }
        let mut this = Self {
            root: root
                .canonicalize()
                .context("resolve trusted project root")?,
            scripts: ScriptPlay::default(),
        };
        if any {
            this.scripts
                .connect()
                .context("start trusted managed runtime")?;
        }
        Ok(Some(this))
    }
    pub(super) fn tick(&mut self, scene: &mut Scene, input: PlayInput, elapsed: f32) -> Result<()> {
        let tick = ScriptTick {
            root: &self.root,
            dt: input.dt,
            elapsed,
            input: input_mask(input),
            hot_reload: true,
            poll_seconds: POLL_SECONDS,
        };
        for note in self.scripts.tick(scene, &tick) {
            match note {
                ScriptNote::Info(m) => log::info!("{m}"),
                ScriptNote::Warn(m) => log::warn!("{m}"),
                // A game must not run silently without its scripts.
                ScriptNote::Failed(m) => bail!(m),
            }
        }
        Ok(())
    }
    pub(super) fn report(&self, scene: &Scene) -> serde_json::Value {
        self.scripts.groups().map(|(name,generation,ids)|serde_json::json!({"type":name,"generation":generation,"entities":ids.iter().map(|id|serde_json::json!({"id":id,"position":scene.world_position(*id).to_array()})).collect::<Vec<_>>()})).collect::<Vec<_>>().into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_names_and_trust() -> Result<()> {
        let mut s = Scene::default_demo();
        let mut named = |name: &str| {
            s.entities[0].script = Some(cairn_scene::scene::ScriptComponent {
                name: name.into(),
                enabled: true,
            });
            script_name(&s.entities[0]).map(|r| r.map(str::to_owned).map_err(str::to_owned))
        };
        assert_eq!(named("RustController"), None);
        assert_eq!(named("cs:../escape"), Some(Err("cs:../escape".into())));
        assert_eq!(named("cs:Move_Cube"), Some(Ok("Move_Cube".into())));
        assert!(ManagedPlay::begin(&s, Path::new("."), false)?.is_none());
        Ok(())
    }
}
