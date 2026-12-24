//! Explicitly trusted managed script execution for the local standalone Player.
//! Uses the same hostfxr/ABI/transactional ManagedSlot as editor Code.
use anyhow::{Context, Result, bail, ensure};
use cairn_scene::{PlayInput, Scene};
use cairn_script_core::managed::{
    ABI_VERSION, Frame, INPUT_BACK, INPUT_FORWARD, INPUT_JUMP, INPUT_LEFT, INPUT_RIGHT,
    ManagedHost, ManagedSlot,
};
use glam::Vec3;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

struct Group {
    slot: ManagedSlot,
    ids: BTreeSet<u64>,
    next_poll: f32,
    issue: Option<String>,
}
pub(super) struct ManagedPlay {
    root: PathBuf,
    host: Option<ManagedHost>,
    groups: BTreeMap<String, Group>,
}
fn script_name(raw: &str) -> Result<Option<&str>> {
    let Some(name) = raw.strip_prefix("cs:") else {
        return Ok(None);
    };
    ensure!(
        !name.is_empty()
            && name.len() <= 96
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "invalid C# component {raw:?}"
    );
    Ok(Some(name))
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
        let any = scene.entities.iter().any(|e| {
            e.script
                .as_ref()
                .is_some_and(|s| s.enabled && s.name.starts_with("cs:"))
        });
        if !trust {
            if any {
                log::warn!(
                    "C# scripts disabled; open a trusted project with --trust-project-scripts to execute them."
                );
            }
            return Ok(None);
        }
        let root = root
            .canonicalize()
            .context("resolve trusted project root")?;
        let mut this = Self {
            root,
            host: None,
            groups: Default::default(),
        };
        if any {
            this.host = Some(ManagedHost::discover().context("start trusted managed runtime")?);
        }
        Ok(Some(this))
    }
    pub(super) fn tick(&mut self, scene: &mut Scene, input: PlayInput, elapsed: f32) -> Result<()> {
        let mask = input_mask(input);
        let mut frames = BTreeMap::<String, Vec<Frame>>::new();
        for e in &scene.entities {
            let Some(s) = &e.script else { continue };
            if !s.enabled {
                continue;
            }
            if let Some(name) = script_name(&s.name)? {
                frames.entry(name.into()).or_default().push(Frame {
                    version: ABI_VERSION,
                    input: mask,
                    entity_id: e.id,
                    dt: input.dt,
                    elapsed,
                    position: e.position.to_array(),
                    rotation: e.rotation_deg.to_array(),
                    scale: e.scale.to_array(),
                });
            }
        }
        self.groups.retain(|n, _| frames.contains_key(n));
        if frames.is_empty() {
            return Ok(());
        }
        if self.host.is_none() {
            self.host = Some(ManagedHost::discover()?);
        }
        let host = self.host.as_ref().unwrap();
        for (name, frame) in frames {
            let path = self
                .root
                .join("scripts")
                .join("out")
                .join(format!("{name}.cs.dll"));
            let g = self.groups.entry(name.clone()).or_insert_with(|| Group {
                slot: ManagedSlot::new(host.clone(), path.clone(), name.clone()),
                ids: Default::default(),
                next_poll: 0.,
                issue: None,
            });
            let ids = frame.iter().map(|f| f.entity_id).collect::<BTreeSet<_>>();
            for id in g.ids.difference(&ids).copied().collect::<Vec<_>>() {
                g.slot.detach(id);
                g.ids.remove(&id);
            }
            g.next_poll -= input.dt;
            let mut deltas = None;
            if g.next_poll <= 0. || ids != g.ids {
                g.next_poll = 0.25;
                let candidate = path
                    .canonicalize()
                    .ok()
                    .filter(|p| p.starts_with(&self.root) && p.is_file());
                if candidate.is_some() {
                    // SAFETY: user explicitly opted into trusted local project code.
                    match unsafe { g.slot.reload(&frame) } {
                        Ok(Some(batch)) => {
                            deltas = Some(batch);
                            g.ids = ids.clone();
                            g.issue = None;
                            log::info!("C# {name}: generation {}", g.slot.generation());
                        }
                        Ok(None) => g.issue = None,
                        Err(e) => {
                            if g.slot.generation() == 0 {
                                return Err(e).context(format!("C# {name} initial load"));
                            } else {
                                warn_once(g, format!("C# {name}: {e}; prior generation retained"));
                            }
                        }
                    }
                } else if g.slot.generation() == 0 {
                    bail!("missing or external managed script {}", path.display());
                } else {
                    warn_once(
                        g,
                        format!("C# {name}: output unavailable; prior generation retained"),
                    );
                }
            }
            if deltas.is_none() {
                let d = frame
                    .iter()
                    .filter(|f| g.slot.is_bound(f.entity_id))
                    .map(|f| g.slot.update(f).map(|d| (f.entity_id, d)))
                    .collect::<Result<Vec<_>, _>>();
                match d {
                    Ok(d) => deltas = Some(d),
                    Err(e) => warn_once(g, format!("C# {name} update discarded: {e}")),
                }
            }
            if let Some(deltas) = deltas {
                for (id, d) in deltas {
                    if let Some(e) = scene.entities.iter_mut().find(|e| e.id == id) {
                        e.position += Vec3::from_array(d.position_offset);
                        e.rotation_deg += Vec3::from_array(d.rotation_offset);
                        e.scale *= Vec3::from_array(d.scale_mul);
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn report(&self, scene: &Scene) -> serde_json::Value {
        self.groups.iter().map(|(name,g)|serde_json::json!({"type":name,"generation":g.slot.generation(),"entities":g.ids.iter().map(|id|serde_json::json!({"id":id,"position":scene.world_position(*id).to_array()})).collect::<Vec<_>>()})).collect::<Vec<_>>().into()
    }
}
fn warn_once(g: &mut Group, msg: String) {
    if g.issue.as_ref() != Some(&msg) {
        log::warn!("{msg}");
        g.issue = Some(msg)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_names_and_trust() -> Result<()> {
        assert_eq!(script_name("RustController")?, None);
        assert_eq!(script_name("cs:Move_Cube")?, Some("Move_Cube"));
        assert!(script_name("cs:../escape").is_err());
        let mut s = Scene::default_demo();
        s.entities[0].script = Some(cairn_scene::scene::ScriptComponent {
            name: "cs:MoveCube".into(),
            enabled: true,
        });
        assert!(ManagedPlay::begin(&s, Path::new("."), false)?.is_none());
        Ok(())
    }
}
