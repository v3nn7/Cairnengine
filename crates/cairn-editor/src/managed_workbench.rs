//! Scene-side adapter for explicitly trusted C# behaviours. Rust slots remain independent.
use super::super::LogLevel;
use cairn_scene::Scene;
use cairn_script_core::managed::{ABI_VERSION, Frame, ManagedHost, ManagedSlot};
use glam::Vec3;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

struct Group {
    slot: ManagedSlot,
    ids: BTreeSet<u64>,
    next_poll: f32,
    force_poll: bool,
    issue: Option<String>,
}
#[derive(Default)]
pub(super) struct ManagedWorkbench {
    host: Option<ManagedHost>,
    groups: BTreeMap<String, Group>,
    host_issue: Option<String>,
}
impl ManagedWorkbench {
    pub(super) fn stop(&mut self) {
        self.groups.clear();
        self.host_issue = None;
    }
    pub(super) fn status(&self) -> String {
        format!(
            "{}/{} C# groups active (successful reload resets private fields)",
            self.groups
                .values()
                .filter(|g| g.slot.generation() > 0)
                .count(),
            self.groups.len()
        )
    }
    pub(super) fn force_poll(&mut self) {
        for g in self.groups.values_mut() {
            g.next_poll = 0.;
            g.force_poll = true;
        }
    }
    pub(super) fn tick(
        &mut self,
        root: &Path,
        scene: &mut Scene,
        dt: f32,
        elapsed: f32,
        input: u32,
        reload: (bool, u32),
    ) -> Vec<(LogLevel, String)> {
        let (hot_reload, poll_ms) = reload;
        let mut frames = BTreeMap::<String, Vec<Frame>>::new();
        for e in &scene.entities {
            let Some(name) = e
                .script
                .as_ref()
                .filter(|s| s.enabled)
                .and_then(|s| s.name.strip_prefix("cs:"))
            else {
                continue;
            };
            if name.is_empty()
                || name.len() > 96
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                continue;
            }
            frames.entry(name.into()).or_default().push(Frame {
                version: ABI_VERSION,
                input,
                entity_id: e.id,
                dt,
                elapsed,
                position: e.position.to_array(),
                rotation: e.rotation_deg.to_array(),
                scale: e.scale.to_array(),
            });
        }
        self.groups.retain(|name, _| frames.contains_key(name));
        let mut logs = vec![];
        if frames.is_empty() {
            return logs;
        }
        if self.host.is_none() {
            match ManagedHost::discover() {
                Ok(h) => {
                    self.host = Some(h);
                    self.host_issue = None;
                    logs.push((LogLevel::Ok, ".NET managed host initialized".into()));
                }
                Err(e) => {
                    let m = format!("C# host unavailable: {e}");
                    if self.host_issue.as_ref() != Some(&m) {
                        logs.push((LogLevel::Warn, m.clone()));
                        self.host_issue = Some(m);
                    }
                    return logs;
                }
            }
        }
        let host = self.host.as_ref().unwrap();
        for (name, frame) in frames {
            let path = root
                .join("scripts")
                .join("out")
                .join(format!("{name}.cs.dll"));
            let g = self.groups.entry(name.clone()).or_insert_with(|| Group {
                slot: ManagedSlot::new(host.clone(), path.clone(), name.clone()),
                ids: Default::default(),
                next_poll: 0.,
                force_poll: true,
                issue: None,
            });
            let ids = frame.iter().map(|f| f.entity_id).collect::<BTreeSet<_>>();
            for id in g.ids.difference(&ids).copied().collect::<Vec<_>>() {
                g.slot.detach(id);
                g.ids.remove(&id);
            }
            g.next_poll -= dt.max(0.);
            let mut deltas = None;
            if g.next_poll <= 0.
                && (hot_reload || g.force_poll || g.slot.generation() == 0 || ids != g.ids)
            {
                g.force_poll = false;
                g.next_poll = poll_ms.clamp(50, 60000) as f32 / 1000.;
                let safe = path
                    .canonicalize()
                    .is_ok_and(|p| p.starts_with(root) && p.is_file());
                if safe {
                    // SAFETY: this adapter is called only after the Code workspace
                    // trust checkbox; C# executes with full process privileges.
                    match unsafe { g.slot.reload(&frame) } {
                        Ok(Some(commit)) => {
                            deltas = Some(commit);
                            g.ids = ids.clone();
                            g.issue = None;
                            logs.push((
                                LogLevel::Ok,
                                format!("C# {name}: generation {} committed", g.slot.generation()),
                            ));
                        }
                        Ok(None) => g.issue = None,
                        Err(e) => report(
                            g,
                            &mut logs,
                            format!("C# {name}: {e}; previous generation retained"),
                        ),
                    }
                } else {
                    report(
                        g,
                        &mut logs,
                        format!("C# {name}: missing or external scripts/out/{name}.cs.dll"),
                    );
                }
            }
            if deltas.is_none() {
                let result = frame
                    .iter()
                    .filter(|f| g.slot.is_bound(f.entity_id))
                    .map(|f| g.slot.update(f).map(|d| (f.entity_id, d)))
                    .collect::<Result<Vec<_>, _>>();
                match result {
                    Ok(d) => deltas = Some(d),
                    Err(e) => report(g, &mut logs, format!("C# {name}: {e}")),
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
        logs
    }
}
fn report(g: &mut Group, logs: &mut Vec<(LogLevel, String)>, msg: String) {
    if g.issue.as_ref() != Some(&msg) {
        logs.push((LogLevel::Warn, msg.clone()));
        g.issue = Some(msg);
    }
}
