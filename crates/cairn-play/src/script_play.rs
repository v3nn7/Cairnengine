//! Runs C# behaviours for one Play session. Shared by the editor and the standalone Player.
use crate::script_world::SceneWorld;
use cairn_components::comp_trigger::{TriggerCandidate, TriggerShape, TriggerVolumeComponent};
use cairn_scene::scene::{Entity, Scene};
use cairn_script_core::managed::{
    ABI_VERSION, Contact, ContactKind, Delta, Frame, ManagedHost, ManagedSlot,
};
use glam::Vec3;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

/// Inputs of one tick. `root` is the canonical root of a project the user trusts.
pub struct ScriptTick<'a> {
    pub root: &'a Path,
    pub dt: f32,
    pub elapsed: f32,
    pub input: u32,
    pub hot_reload: bool,
    pub poll_seconds: f32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptNote {
    Info(String),
    /// The previous generation keeps running.
    Warn(String),
    /// These scripts never started.
    Failed(String),
}
struct Group {
    slot: ManagedSlot,
    ids: BTreeSet<u64>,
    /// Entities seen by the last start attempt; a failing one waits for the next poll.
    tried: BTreeSet<u64>,
    next_poll: f32,
    force_poll: bool,
}
#[derive(Default)]
pub struct ScriptPlay {
    host: Option<ManagedHost>,
    groups: BTreeMap<String, Group>,
    triggers: BTreeMap<u64, TriggerVolumeComponent>,
    issues: Issues,
}
/// Last reported problem per script type and stage, so it is not repeated every frame.
#[derive(Default)]
struct Issues(BTreeMap<(String, &'static str), String>);
impl Issues {
    fn report(
        &mut self,
        name: &str,
        stage: &'static str,
        note: ScriptNote,
        notes: &mut Vec<ScriptNote>,
    ) {
        let (ScriptNote::Info(m) | ScriptNote::Warn(m) | ScriptNote::Failed(m)) = &note;
        let key = (name.to_owned(), stage);
        if self.0.get(&key) != Some(m) {
            self.0.insert(key, m.clone());
            notes.push(note);
        }
    }
    fn clear(&mut self, name: &str, stage: &'static str) {
        if !self.0.is_empty() {
            self.0.remove(&(name.to_owned(), stage));
        }
    }
}

/// Type name of an enabled C# component. Invalid names are returned as `Err`.
pub fn script_name(e: &Entity) -> Option<Result<&str, &str>> {
    let raw = e.script.as_ref().filter(|s| s.enabled)?.name.as_str();
    let name = raw.strip_prefix("cs:")?;
    let valid = !name.is_empty()
        && name.len() <= 96
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    Some(if valid { Ok(name) } else { Err(raw) })
}

impl ScriptPlay {
    /// Starts .NET early, so a missing runtime is reported before the first frame.
    pub fn connect(&mut self) -> io::Result<()> {
        if self.host.is_none() {
            self.host = Some(ManagedHost::discover()?);
        }
        Ok(())
    }
    /// Releases script instances. .NET itself stays loaded.
    pub fn stop(&mut self) {
        self.groups.clear();
        self.triggers.clear();
        self.issues = Issues::default();
    }
    /// Checks for new builds on the next tick even with hot reload off.
    pub fn force_poll(&mut self) {
        for g in self.groups.values_mut() {
            g.next_poll = 0.;
            g.force_poll = true;
        }
    }
    /// `(type name, generation, entity IDs)`
    pub fn groups(&self) -> impl Iterator<Item = (&str, u64, &BTreeSet<u64>)> {
        self.groups
            .iter()
            .map(|(name, g)| (name.as_str(), g.slot.generation(), &g.ids))
    }
    pub fn tick(&mut self, scene: &mut Scene, tick: &ScriptTick<'_>) -> Vec<ScriptNote> {
        let mut notes = vec![];
        let mut names = BTreeSet::new();
        for e in &scene.entities {
            match script_name(e) {
                Some(Ok(name)) => _ = names.insert(name.to_owned()),
                Some(Err(raw)) => {
                    let note = ScriptNote::Failed(format!("invalid C# component {raw:?}"));
                    self.issues.report(raw, "name", note, &mut notes);
                }
                None => {}
            }
        }
        self.groups.retain(|name, _| names.contains(name));
        if names.is_empty() {
            self.triggers.clear();
            return notes;
        }
        if self.host.is_none() {
            match self.connect() {
                Ok(()) => notes.push(ScriptNote::Info(".NET managed host initialized".into())),
                Err(e) => {
                    let note = ScriptNote::Failed(format!("C# host unavailable: {e}"));
                    self.issues.report("", "host", note, &mut notes);
                    return notes;
                }
            }
        }
        let contacts = self.contacts(scene);
        for name in names {
            self.tick_group(&name, scene, tick, &contacts, &mut notes);
        }
        notes
    }
    fn tick_group(
        &mut self,
        name: &str,
        scene: &mut Scene,
        tick: &ScriptTick<'_>,
        contacts: &[Contact],
        notes: &mut Vec<ScriptNote>,
    ) {
        // Read now: an earlier script type may have moved or destroyed these entities.
        let frames = frames(scene, name, tick);
        let ids = frames.iter().map(|f| f.entity_id).collect::<BTreeSet<_>>();
        let host = self.host.as_ref().expect("connected before ticking");
        let path = tick.root.join(format!("scripts/out/{name}.cs.dll"));
        let g = self.groups.entry(name.into()).or_insert_with(|| Group {
            slot: ManagedSlot::new(host.clone(), path.clone(), name.into()),
            ids: BTreeSet::new(),
            tried: BTreeSet::new(),
            next_poll: 0.,
            force_poll: true,
        });
        for id in g.ids.difference(&ids).copied().collect::<Vec<_>>() {
            g.slot.detach(id);
            g.ids.remove(&id);
        }
        g.tried.retain(|id| ids.contains(id));
        if frames.is_empty() {
            return;
        }
        g.next_poll -= tick.dt.max(0.);
        let due = g.next_poll <= 0.;
        if due {
            g.next_poll = tick.poll_seconds;
        }
        let issues = &mut self.issues;
        if due && (tick.hot_reload || g.force_poll || g.slot.generation() == 0) {
            g.force_poll = false;
            let inside = path
                .canonicalize()
                .is_ok_and(|p| p.starts_with(tick.root) && p.is_file());
            let result = if inside {
                // SAFETY: the caller ticks only projects the user explicitly trusted.
                transaction(scene, |w| unsafe { g.slot.reload(&frames, contacts, w) })
            } else {
                Err(io::Error::other(format!(
                    "missing or external scripts/out/{name}.cs.dll"
                )))
            };
            match result {
                Ok(true) => {
                    g.ids.clone_from(&ids);
                    g.tried = ids;
                    for stage in ["build", "start", "update"] {
                        issues.clear(name, stage);
                    }
                    notes.push(ScriptNote::Info(format!(
                        "C# {name}: generation {} committed",
                        g.slot.generation()
                    )));
                    return; // The first Update already ran.
                }
                Ok(false) => issues.clear(name, "build"),
                Err(e) => {
                    let note = if g.slot.generation() == 0 {
                        ScriptNote::Failed(format!("C# {name}: {e}"))
                    } else {
                        ScriptNote::Warn(format!("C# {name}: {e}; previous generation retained"))
                    };
                    issues.report(name, "build", note, notes);
                }
            }
        }
        if g.slot.generation() == 0 {
            return;
        }
        for f in &frames {
            let id = f.entity_id;
            if g.ids.contains(&id) || (g.tried.contains(&id) && !due) {
                continue;
            }
            g.tried.insert(id);
            match transaction(scene, |w| g.slot.attach(f, w).map(|()| Some(vec![]))) {
                Ok(_) => _ = g.ids.insert(id),
                Err(e) => {
                    let note = ScriptNote::Warn(format!("C# {name}, entity {id}: {e}"));
                    issues.report(name, "start", note, notes);
                }
            }
        }
        if g.ids == ids {
            issues.clear(name, "start");
        }
        match transaction(scene, |w| g.slot.update(&frames, contacts, w).map(Some)) {
            Ok(_) => issues.clear(name, "update"),
            Err(e) => {
                let note = ScriptNote::Warn(format!("C# {name} update discarded: {e}"));
                issues.report(name, "update", note, notes);
            }
        }
    }
    /// Overlaps since the last tick, reported to both sides. Uses the engine's trigger rule:
    /// an entity is inside when its origin is inside the volume.
    fn contacts(&mut self, scene: &Scene) -> Vec<Contact> {
        let mut volumes = BTreeMap::new();
        for e in &scene.entities {
            let old = self.triggers.remove(&e.id);
            if let Some(volume) = trigger_volume(scene, e, old) {
                volumes.insert(e.id, volume);
            }
        }
        // A volume removed from the scene still ends its overlaps.
        let mut out = vec![];
        for (id, mut volume) in std::mem::take(&mut self.triggers) {
            report(id, &volume.clear_occupants(), ContactKind::Exit, &mut out);
        }
        if volumes.is_empty() {
            return out;
        }
        let movers = scene
            .entities
            .iter()
            .filter(|e| {
                e.rigidbody.is_some()
                    || e.camera_component.as_ref().is_some_and(|c| c.is_main)
                    || script_name(e).is_some_and(|n| n.is_ok())
            })
            .map(|e| TriggerCandidate::new(e.id, scene.world_position(e.id), 1))
            .collect::<Vec<_>>();
        for (&id, volume) in &mut volumes {
            let (_, rotation, origin) = scene.world_matrix(id).to_scale_rotation_translation();
            let others = movers
                .iter()
                .filter(|m| m.entity_id != id)
                .copied()
                .collect::<Vec<_>>();
            let diff = volume.update(origin, rotation, &others);
            report(id, &diff.entered, ContactKind::Enter, &mut out);
            report(id, &diff.stayed, ContactKind::Stay, &mut out);
            report(id, &diff.exited, ContactKind::Exit, &mut out);
        }
        self.triggers = volumes;
        out
    }
}
fn report(trigger: u64, movers: &[u64], kind: ContactKind, out: &mut Vec<Contact>) {
    for &mover in movers {
        for (entity, other) in [(trigger, mover), (mover, trigger)] {
            out.push(Contact {
                entity,
                other,
                kind,
            });
        }
    }
}
/// Private copy of an entity's volume, because the scene's own one tracks only the player.
fn trigger_volume(
    scene: &Scene,
    e: &Entity,
    old: Option<TriggerVolumeComponent>,
) -> Option<TriggerVolumeComponent> {
    let source = match (&e.trigger, &e.box_collider) {
        (Some(volume), _) => volume.clone(),
        (None, Some(c)) if c.is_trigger => {
            // Trigger volumes ignore entity scale, box colliders do not.
            let matrix = scene.world_matrix(e.id);
            let scale = [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(|a| a.length());
            let scale = Vec3::from_array(scale);
            TriggerVolumeComponent::new(TriggerShape::Box {
                half_extents: (c.size * scale).abs() * 0.5,
            })
            .with_offset(c.center * scale)
        }
        _ => return None,
    };
    let Some(mut volume) = old else {
        let mut volume = source;
        // Forget what the player already did to this volume, but keep an authored spent state.
        if volume.occupant_count() > 0 {
            volume.reset();
        }
        return Some(volume);
    };
    volume.shape = source.shape;
    volume.offset = source.offset;
    volume.layer_mask = source.layer_mask;
    volume.enabled = source.enabled;
    volume.one_shot = source.one_shot;
    Some(volume)
}
fn frames(scene: &Scene, name: &str, tick: &ScriptTick<'_>) -> Vec<Frame> {
    scene
        .entities
        .iter()
        .filter(|e| script_name(e) == Some(Ok(name)))
        .map(|e| Frame {
            version: ABI_VERSION,
            input: tick.input,
            entity_id: e.id,
            dt: tick.dt,
            elapsed: tick.elapsed,
            position: e.position.to_array(),
            rotation: e.rotation_deg.to_array(),
            scale: e.scale.to_array(),
        })
        .collect()
}
/// Runs scripts against the scene. `Ok(false)` means nothing ran; `Err` undoes everything.
fn transaction(
    scene: &mut Scene,
    run: impl FnOnce(&mut SceneWorld<'_>) -> io::Result<Option<Vec<(u64, Delta)>>>,
) -> io::Result<bool> {
    let mut world = SceneWorld::new(scene);
    match run(&mut world) {
        Ok(Some(deltas)) => {
            world.commit(&deltas);
            Ok(true)
        }
        Ok(None) => Ok(false),
        Err(e) => {
            world.rollback();
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_components::comp_health::HealthComponent;
    use cairn_scene::scene::{BoxColliderComponent, RigidbodyComponent, ScriptComponent};
    use cairn_script_core::managed::{INPUT_FORWARD, INPUT_LEFT, INPUT_RIGHT};

    fn empty() -> Scene {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        scene
    }
    fn by_name<'a>(scene: &'a mut Scene, name: &str) -> &'a mut Entity {
        scene.entities.iter_mut().find(|e| e.name == name).unwrap()
    }
    #[test]
    fn trigger_overlaps_reach_both_sides_once() {
        let mut scene = empty();
        let zone = scene.add_cube("Zone", Vec3::ZERO);
        let ball = scene.add_cube("Ball", Vec3::X * 5.);
        scene.add_cube("Scenery", Vec3::ZERO); // Neither moves nor listens.
        by_name(&mut scene, "Zone").scale = Vec3::splat(4.);
        by_name(&mut scene, "Zone").box_collider = Some(BoxColliderComponent {
            is_trigger: true,
            ..Default::default()
        });
        by_name(&mut scene, "Ball").rigidbody = Some(RigidbodyComponent::default());
        let mut play = ScriptPlay::default();
        let pair = |kind| {
            [(zone, ball), (ball, zone)].map(|(entity, other)| Contact {
                entity,
                other,
                kind,
            })
        };
        assert!(play.contacts(&scene).is_empty());
        by_name(&mut scene, "Ball").position = Vec3::X * 1.9; // Scaled half size is 2.
        assert_eq!(play.contacts(&scene), pair(ContactKind::Enter));
        assert_eq!(play.contacts(&scene), pair(ContactKind::Stay));
        scene.delete_entity_recursive(zone);
        assert_eq!(play.contacts(&scene), pair(ContactKind::Exit));
        assert!(play.contacts(&scene).is_empty());
    }
    /// Uses the host and fixtures built by scripts/verify-managed.ps1.
    #[test]
    #[ignore = "requires local official .NET host and compiled fixtures"]
    fn real_csharp_uses_entities_raycasts_and_triggers() -> io::Result<()> {
        let fixtures = std::env::var_os("CAIRN_MANAGED_TEST").expect("CAIRN_MANAGED_TEST");
        let fixtures = Path::new(&fixtures).canonicalize()?;
        let root = fixtures.join(format!("world-{}", std::process::id()));
        std::fs::create_dir_all(root.join("scripts/out"))?;
        std::fs::copy(
            fixtures.join("v1/MoveCube.cs.dll"),
            root.join("scripts/out/WorldProbe.cs.dll"),
        )?;
        let mut scene = empty();
        let probe = scene.add_empty("Probe", None);
        by_name(&mut scene, "Probe").script = Some(ScriptComponent {
            name: "cs:WorldProbe".into(),
            enabled: true,
        });
        scene.add_empty("Zone", None);
        by_name(&mut scene, "Zone").tag = "Pickup".into();
        by_name(&mut scene, "Zone").trigger = Some(TriggerVolumeComponent::default());
        scene.add_cube("Wall", Vec3::Z * 10.);
        by_name(&mut scene, "Wall").health = Some(HealthComponent::new(100.));

        let mut play = ScriptPlay {
            host: Some(ManagedHost::from_bridge(
                &fixtures.join("host/Cairn.Managed.Host.dll"),
            )?),
            ..Default::default()
        };
        let mut step = |scene: &mut Scene, input| {
            let tick = ScriptTick {
                root: &root,
                dt: 0.02,
                elapsed: 0.,
                input,
                hot_reload: true,
                poll_seconds: 0.25,
            };
            play.tick(scene, &tick)
        };
        let count =
            |scene: &Scene, name: &str| scene.entities.iter().filter(|e| e.name == name).count();

        // Start creates, OnTriggerEnter destroys.
        let notes = step(&mut scene, 0);
        assert!(matches!(&notes[..], [ScriptNote::Info(_)]), "{notes:?}");
        assert_eq!(by_name(&mut scene, "Copy").position, Vec3::Y * 50.);
        assert_eq!(count(&scene, "enter Probe Zone"), 1);
        assert_eq!(count(&scene, "Zone"), 0);

        // Exit arrives although the other side is gone. The ray hits the wall's near face.
        assert_eq!(step(&mut scene, INPUT_FORWARD), []);
        assert_eq!(count(&scene, "exit Probe False 0"), 1);
        assert_eq!(by_name(&mut scene, "Wall").position, Vec3::Z * 9.5);
        assert_eq!(by_name(&mut scene, "Wall").health.as_ref().unwrap().hp, 75.);
        assert_eq!(by_name(&mut scene, "Wall").opacity, 0.5);

        // A spawned script starts next tick and does not restart the running one.
        assert_eq!(step(&mut scene, INPUT_LEFT), []);
        assert_eq!(step(&mut scene, 0), []);
        let updates = |scene: &Scene| {
            let probes = scene.entities.iter().filter(|e| e.name == "Probe");
            probes.map(|e| e.color[0]).collect::<Vec<_>>()
        };
        assert_eq!(updates(&scene), [4., 1.]);

        // A throwing Update leaves no trace and is reported once.
        let before = scene.entities.len();
        let notes = step(&mut scene, INPUT_RIGHT);
        assert!(
            matches!(&notes[..], [ScriptNote::Warn(m)] if m.contains("intentional update error")),
            "{notes:?}"
        );
        assert_eq!(step(&mut scene, INPUT_RIGHT), []);
        assert_eq!((scene.entities.len(), count(&scene, "Leak")), (before, 0));
        assert_eq!(scene.world_position(probe), Vec3::ZERO);
        assert_eq!(updates(&scene), [4., 1.]);
        assert_eq!(step(&mut scene, 0), []);
        assert_eq!(updates(&scene), [7., 2.]);
        play.stop();
        std::fs::remove_dir_all(&root)
    }
}
