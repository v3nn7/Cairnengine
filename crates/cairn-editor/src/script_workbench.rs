//! Code-workspace adapter: explicit trusted native DLL execution; resumable
//! debugger for the deterministic visual-graph interpreter, never native Rust frames.
use super::{EditorState, LogLevel};
#[cfg(any(windows, target_os = "linux"))]
#[path = "managed_workbench.rs"]
mod managed_workbench;
use cairn_rimgui::toggle as checkbox;
use cairn_scene::Scene;
#[cfg(windows)]
use cairn_script_core::{
    next_57_script_reload::{NativeDll, ScriptSlot, StatePolicy},
    scripting::{CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext, ScriptTransformDelta},
};
use cairn_script_core::{
    next_58_script_debugger::{Command, Debugger, Failure, Progress, Site, Snapshot},
    visual_script::{VisualScript, VisualScriptOutput},
};
#[cfg(windows)]
use glam::Vec3;
use rimgui::{
    Context, button, im_col32, input_text_hint, separator, text_colored, text_disabled,
    text_wrapped,
};
use serde::Deserialize;
#[cfg(windows)]
use std::collections::{BTreeMap, BTreeSet};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

#[cfg(windows)]
struct NativeGroup {
    slot: ScriptSlot<NativeDll>,
    bound: BTreeSet<u64>,
    next_poll: f32,
    issue: Option<String>,
    force_poll: bool,
}
#[derive(Default)]
pub(super) struct ScriptWorkbench {
    trusted: Option<PathBuf>,
    #[cfg(windows)]
    groups: BTreeMap<String, NativeGroup>,
    #[cfg(any(windows, target_os = "linux"))]
    managed: managed_workbench::ManagedWorkbench,
    reload_status: String,
    debugger: DebugControl,
    debug_tab: bool,
    break_node: String,
    debug_document: Option<PathBuf>,
}
#[derive(Deserialize)]
struct VisualFile {
    version: u32,
    script: VisualScript,
}
#[derive(Default)]
struct DebugControl {
    command: Option<mpsc::Sender<Command>>,
    events: Option<mpsc::Receiver<Result<Progress<VisualScriptOutput>, Failure>>>,
    snapshot: Option<Snapshot>,
    status: String,
    waiting: bool,
    output: Option<VisualScriptOutput>,
}
impl DebugControl {
    fn start(&mut self, script: VisualScript, node: Option<u32>) {
        *self = Self::default();
        let (send, recv) = mpsc::channel::<Command>();
        let (out, events) = mpsc::channel();
        std::thread::spawn(move || {
            let mut debug = Debugger::new("Saved visual graph");
            debug.set_breakpoint(Site::Entry, true);
            if let Some(id) = node {
                debug.set_breakpoint(Site::Node(id), true);
            }
            match debug.visual(&script) {
                Ok(mut session) => {
                    let mut command = Command::Continue;
                    loop {
                        let result = session.resume(command);
                        let paused = matches!(&result, Ok(Progress::Paused(..)));
                        if out.send(result).is_err() || !paused {
                            break;
                        }
                        command = match recv.recv() {
                            Ok(c) => c,
                            Err(_) => break,
                        };
                    }
                }
                Err(f) => {
                    let _ = out.send(Err(f));
                }
            }
        });
        self.command = Some(send);
        self.events = Some(events);
        self.waiting = true;
        self.status = "Starting interpreter".into();
    }
    fn poll(&mut self) {
        if let Some(events) = &self.events {
            match events.try_recv() {
                Ok(Ok(Progress::Paused(reason, snapshot))) => {
                    self.snapshot = Some(snapshot);
                    self.waiting = false;
                    self.status = format!("Paused: {reason:?}");
                }
                Ok(Ok(Progress::Complete(output))) => {
                    self.status = format!(
                        "Completed: {} log(s), {} scene update(s)",
                        output.logs.len(),
                        output.position_updates.len()
                    );
                    self.output = Some(output);
                    self.waiting = false;
                    self.snapshot = None;
                    self.events = None;
                    self.command = None;
                }
                Ok(Err(f)) => {
                    self.status = format!("Failed: {f}");
                    self.snapshot = Some(*f.snapshot);
                    self.waiting = false;
                    self.events = None;
                    self.command = None;
                }
                Ok(Ok(Progress::Ended)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.waiting = false;
                    self.events = None;
                    self.command = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }
    fn resume(&mut self, command: Command) {
        if !self.waiting
            && let Some(tx) = &self.command
            && tx.send(command).is_ok()
        {
            self.waiting = true;
            self.status = "Evaluating graph".into();
        }
    }
}
fn load_visual(root: Option<&Path>, scene: Option<&Path>) -> anyhow::Result<VisualScript> {
    use anyhow::{Context as _, ensure};
    let root = root.context("Open a project")?.canonicalize()?;
    let scene = scene.context("Open a saved scene")?.canonicalize()?;
    ensure!(
        scene.is_file() && scene.starts_with(&root),
        "The scene is outside this project"
    );
    let file = scene
        .with_file_name(format!(
            "{}.visual.json",
            scene.file_name().unwrap_or_default().to_string_lossy()
        ))
        .canonicalize()?;
    ensure!(
        file.starts_with(&root) && file.is_file(),
        "Graph is outside project"
    );
    ensure!(
        std::fs::metadata(&file)?.len() <= 32 * 1024 * 1024,
        "Graph exceeds 32 MiB"
    );
    let v: VisualFile = serde_json::from_slice(&std::fs::read(file)?)?;
    ensure!(v.version == 1, "Unknown graph version");
    Ok(v.script)
}
fn trusted_root(root: Option<&Path>) -> Option<PathBuf> {
    root.and_then(|r| r.canonicalize().ok())
        .filter(|r| r.is_dir())
}

impl ScriptWorkbench {
    /// Source editor remains visible when this returns false.
    pub(super) fn show(
        &mut self,
        ctx: &mut Context,
        root: Option<&Path>,
        doc: Option<&Path>,
        playing: bool,
        reload: bool,
    ) -> bool {
        if self.debug_document.as_deref() != doc {
            self.debugger = Default::default();
            self.debug_document = doc.map(Path::to_path_buf);
        }
        if button(
            ctx,
            if self.debug_tab {
                "Return to source"
            } else {
                "Visual debugger"
            },
        ) {
            self.debug_tab = !self.debug_tab;
        }
        ctx.same_line();
        let canonical = trusted_root(root);
        let mut trust = canonical.is_some() && self.trusted == canonical;
        ctx.begin_disabled(
            playing || canonical.is_none() || !cfg!(any(windows, target_os = "linux")),
        );
        if checkbox(
            ctx,
            "Trust Rust and C# project scripts this session",
            &mut trust,
        ) {
            self.trusted = if trust { canonical } else { None };
        }
        ctx.end_disabled();
        text_disabled(
            ctx,
            if cfg!(windows) {
                "Rust/C# scripts execute at full process privileges. C# uses cs:Type in the Script component and scripts/out/Type.cs.dll."
            } else if cfg!(target_os = "linux") {
                "C# runs trusted code with full process privileges. Native Rust reload is Windows-only."
            } else {
                "Managed and native script loading are unavailable on this platform."
            },
        );
        text_disabled(
            ctx,
            if reload {
                "Hot reload polling enabled in Preferences"
            } else {
                "Hot reload polling disabled; explicit successful builds can reload"
            },
        );
        text_wrapped(ctx, &self.reload_status);
        separator(ctx);
        if !self.debug_tab {
            return false;
        }
        self.debugger.poll();
        text_wrapped(
            ctx,
            "Debug the scene's saved visual graph. The native DLL ABI has no Rust source-level frames, breakpoints or locals. Visual sessions are suspended between graph operations and never apply scene effects while paused.",
        );
        ctx.set_next_item_width(140.0);
        input_text_hint(
            ctx,
            "##debug_break",
            "Node ID (optional)",
            &mut self.break_node,
            20,
        );
        ctx.same_line();
        ctx.begin_disabled(playing);
        if button(ctx, "Debug saved graph") {
            let parsed = if self.break_node.trim().is_empty() {
                Ok(None)
            } else {
                self.break_node
                    .trim()
                    .parse::<u32>()
                    .map(Some)
                    .map_err(anyhow::Error::from)
            };
            match parsed.and_then(|node| load_visual(root, doc).map(|script| (script, node))) {
                Ok((script, node)) => self.debugger.start(script, node),
                Err(e) => {
                    self.debugger = Default::default();
                    self.debugger.status = format!("Cannot start: {e:#}");
                }
            }
        }
        ctx.end_disabled();
        if self.debugger.command.is_some() {
            for (i, (label, cmd)) in [
                ("Continue", Command::Continue),
                ("Step into", Command::StepInto),
                ("Step over", Command::StepOver),
                ("Step out", Command::StepOut),
            ]
            .into_iter()
            .enumerate()
            {
                if i > 0 {
                    ctx.same_line();
                }
                ctx.begin_disabled(self.debugger.waiting || playing);
                if button(ctx, label) {
                    self.debugger.resume(cmd);
                }
                ctx.end_disabled();
            }
            ctx.same_line();
            if button(ctx, "Cancel") {
                self.debugger = Default::default();
                self.debugger.status = "Cancelled; output discarded.".into();
            }
        }
        text_colored(ctx, im_col32(76, 146, 214, 255), &self.debugger.status);
        if let Some(snapshot) = &self.debugger.snapshot {
            cairn_rimgui::eyebrow(ctx, "CALL STACK", "Innermost first");
            for frame in &snapshot.stack {
                text_wrapped(
                    ctx,
                    &format!("{:?}  {}  {:?}", frame.site, frame.operation, frame.port),
                );
            }
            if snapshot.omitted_frames > 0 {
                text_disabled(
                    ctx,
                    &format!("{} additional frames", snapshot.omitted_frames),
                );
            }
            cairn_rimgui::eyebrow(ctx, "LOCALS", "Read-only values");
            for (name, value) in &snapshot.locals {
                text_wrapped(ctx, &format!("{name}: {value:?}"));
            }
        }
        if let Some(out) = &self.debugger.output {
            cairn_rimgui::eyebrow(ctx, "RESULT", "Preview only");
            text_wrapped(
                ctx,
                &format!(
                    "{} transform update(s), {} output message(s). To apply edits, use Visual > Run on scene.",
                    out.position_updates.len(),
                    out.logs.len()
                ),
            );
            for update in &out.position_updates {
                text_wrapped(
                    ctx,
                    &format!("Entity #{}: Y -> {:.3}", update.entity_id, update.y),
                );
            }
        }
        true
    }
    pub(super) fn stop(&mut self) {
        #[cfg(windows)]
        self.groups.clear();
        #[cfg(any(windows, target_os = "linux"))]
        self.managed.stop();
        self.debugger = Default::default();
        self.reload_status = "Play stopped; script generations released.".into();
    }
    pub(super) fn begin(&mut self, root: Option<&Path>) {
        self.stop();
        self.reload_status =
            if trusted_root(root).is_some_and(|r| self.trusted.as_ref() == Some(&r)) {
                "Trusted SDK group loader active. First game tick loads compatible DLLs.".into()
            } else {
                "Scripts blocked: opt in through Code before entering Play.".into()
            };
    }
    /// Forced poll after successful editor build; no other output starts automatically.
    pub(super) fn build_succeeded(&mut self) {
        #[cfg(windows)]
        for group in self.groups.values_mut() {
            group.force_poll = true;
            group.next_poll = 0.0;
        }
        #[cfg(any(windows, target_os = "linux"))]
        self.managed.force_poll();
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tick(
        &mut self,
        root: Option<&Path>,
        scene: &mut Scene,
        dt: f32,
        elapsed: f32,
        compiling: bool,
        hot_reload: bool,
        poll_ms: u32,
        input: u32,
    ) -> Vec<(LogLevel, String)> {
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (
                root, scene, dt, elapsed, compiling, hot_reload, poll_ms, input,
            );
            Vec::new()
        }
        #[cfg(target_os = "linux")]
        {
            let _ = compiling;
            let Some(root) = trusted_root(root).filter(|r| self.trusted.as_ref() == Some(r)) else {
                return Vec::new();
            };
            let logs = self
                .managed
                .tick(&root, scene, dt, elapsed, input, (hot_reload, poll_ms));
            self.reload_status = self.managed.status();
            logs
        }
        #[cfg(windows)]
        {
            let Some(root) = trusted_root(root).filter(|r| self.trusted.as_ref() == Some(r)) else {
                return Vec::new();
            };
            let mut frames: BTreeMap<String, Vec<ScriptTickContext>> = BTreeMap::new();
            for entity in &scene.entities {
                if let Some(s) = &entity.script
                    && s.enabled
                    && valid_name(&s.name)
                {
                    frames
                        .entry(s.name.clone())
                        .or_default()
                        .push(ScriptTickContext {
                            abi_version: CAIRN_SCRIPT_ABI_VERSION,
                            entity_id: entity.id,
                            dt,
                            elapsed,
                            position: entity.position.to_array(),
                            rotation_deg: entity.rotation_deg.to_array(),
                            scale: entity.scale.to_array(),
                        });
                }
            }
            self.groups.retain(|name, _| frames.contains_key(name));
            let mut logs =
                self.managed
                    .tick(&root, scene, dt, elapsed, input, (hot_reload, poll_ms));
            let mut deltas = Vec::<(u64, ScriptTransformDelta)>::new();
            for (name, frame) in frames {
                let path = root.join("scripts").join("out").join(format!("{name}.dll"));
                let group = self
                    .groups
                    .entry(name.clone())
                    .or_insert_with(|| NativeGroup {
                        slot: ScriptSlot::new(path.clone()),
                        bound: BTreeSet::new(),
                        next_poll: 0.0,
                        issue: None,
                        force_poll: true,
                    });
                let ids: BTreeSet<_> = frame.iter().map(|c| c.entity_id).collect();
                for id in group.bound.difference(&ids).copied().collect::<Vec<_>>() {
                    group.slot.detach(id);
                    group.bound.remove(&id);
                }
                group.next_poll -= dt.max(0.0);
                let changed = ids != group.bound;
                let poll_due = group.next_poll <= 0.0;
                let should_poll = !compiling
                    && poll_due
                    && (changed || group.slot.generation() == 0 || hot_reload || group.force_poll);
                let mut committed = false;
                if should_poll {
                    group.force_poll = false;
                    group.next_poll = poll_ms.clamp(50, 60000) as f32 / 1000.0;
                    // The trust checkbox is a deliberate full-privilege opt-in.
                    // Verify the exact path and dependency directory stay within the project.
                    let safe = path.canonicalize().is_ok_and(|p| p.starts_with(&root))
                        && path
                            .parent()
                            .and_then(|p| p.canonicalize().ok())
                            .is_some_and(|p| p.starts_with(&root));
                    if safe {
                        // SAFETY: explicit local project trust, SDK ABI compatibility is checked by the slot.
                        match unsafe { group.slot.try_reload_dll(&frame, StatePolicy::Preserve) } {
                            Ok(Some(commit)) => {
                                group.bound = ids.clone();
                                group.issue = None;
                                committed = true;
                                deltas.extend(commit.deltas);
                                logs.push((LogLevel::Ok,format!("Script {name}: generation {} committed ({} state(s) restored)",commit.generation,commit.restored.len())));
                            }
                            Ok(None) => group.issue = None,
                            Err(e) => {
                                let msg =
                                    format!("Script {name}: {e}; previous generation retained");
                                if group.issue.as_ref() != Some(&msg) {
                                    logs.push((LogLevel::Warn, msg.clone()));
                                    group.issue = Some(msg);
                                }
                            }
                        }
                    } else {
                        let msg = format!(
                            "Script {name}: missing or external DLL; previous generation retained"
                        );
                        if group.issue.as_ref() != Some(&msg) {
                            logs.push((LogLevel::Warn, msg.clone()));
                            group.issue = Some(msg);
                        }
                    }
                }
                if !committed {
                    let mut next = Vec::new();
                    let mut failed = false;
                    for &ctx in &frame {
                        if group.bound.contains(&ctx.entity_id) {
                            match group.slot.update(ctx) {
                                Ok(delta) => next.push((ctx.entity_id, delta)),
                                Err(e) => {
                                    let msg = format!("Script {name}: {e}");
                                    if group.issue.as_ref() != Some(&msg) {
                                        logs.push((LogLevel::Warn, msg.clone()));
                                        group.issue = Some(msg);
                                    }
                                    failed = true;
                                    break;
                                }
                            }
                        }
                    }
                    if !failed {
                        deltas.extend(next);
                    }
                }
            }
            for (id, delta) in deltas {
                if let Some(entity) = scene.entities.iter_mut().find(|e| e.id == id) {
                    entity.position += Vec3::from_array(delta.position_offset);
                    entity.rotation_deg += Vec3::from_array(delta.rotation_offset_deg);
                    entity.scale *= Vec3::from_array(delta.scale_mul);
                }
            }
            let active = self
                .groups
                .values()
                .filter(|g| g.slot.generation() > 0)
                .count();
            self.reload_status = format!(
                "{active}/{} Rust groups active; compatible state preserved. {}",
                self.groups.len(),
                self.managed.status()
            );
            logs
        }
    }
}
#[cfg(windows)]
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
pub(super) fn tick(state: &mut EditorState, controls: cairn_scene::PlayInput) {
    use cairn_script_core::managed::*;
    let dt = controls.dt;
    let input = [
        (controls.forward, INPUT_FORWARD),
        (controls.backward, INPUT_BACK),
        (controls.left, INPUT_LEFT),
        (controls.right, INPUT_RIGHT),
        (controls.jump, INPUT_JUMP),
    ]
    .into_iter()
    .filter(|(pressed, _)| *pressed)
    .fold(0, |mask, (_, flag)| mask | flag);
    let logs = state.script_workbench.tick(
        state.project.as_ref().map(|p| p.root_dir.as_path()),
        &mut state.scene,
        dt,
        state.play_elapsed,
        state.is_compiling_script,
        state.prefs_scripting.hot_reload_enabled,
        state.prefs_scripting.hot_reload_poll_ms,
        input,
    );
    for (level, message) in logs {
        state.log(level, message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_script_core::visual_script::{EntityYUpdate, ScriptNode};
    use std::time::{Duration, Instant};

    fn wait(control: &mut DebugControl) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while control.waiting && Instant::now() < deadline {
            control.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            !control.waiting,
            "Debugger worker did not report a boundary"
        );
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    #[ignore = "requires local .NET SDK and built engine bridge"]
    fn generated_csharp_behaviour_plays_reloads_and_preserves_legacy_sources() -> anyhow::Result<()>
    {
        use cairn_tools::{ProjectManifest, ProjectTemplate, ScriptLanguage, managed_authoring};
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("cairn_workbench_{}_{stamp}", std::process::id()));
        ProjectManifest::create_project_dir_with_template(
            &root,
            "CSharp Proof",
            ProjectTemplate::Empty3DWorld,
        )?;
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _scratch = Scratch(root.clone());
        let manifest = ProjectManifest::load(&root)?;
        assert_eq!(manifest.script_language, ScriptLanguage::CSharp);
        let (source, original) =
            managed_authoring::create_source(&root, manifest.script_language, "MoveProbe")?;
        let build = managed_authoring::compile(&root, &source)?;
        let mut scene = Scene::load(&root.join(&manifest.entry_scene))?;
        let id = scene.add_cube("Managed Marker", glam::Vec3::new(0., 2., 0.));
        scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .unwrap()
            .script = Some(cairn_scene::scene::ScriptComponent {
            name: "cs:MoveProbe".into(),
            enabled: true,
        });
        let mut bench = ScriptWorkbench {
            trusted: root.canonicalize().ok(),
            ..Default::default()
        };
        bench.begin(Some(&root));
        let logs = bench.tick(Some(&root), &mut scene, 0.5, 0.5, false, false, 200, 0);
        assert!(
            logs.iter()
                .any(|(_, m)| m.contains("generation 1 committed")),
            "{logs:?}"
        );
        let x = |scene: &Scene| {
            scene
                .entities
                .iter()
                .find(|e| e.id == id)
                .unwrap()
                .position
                .x
        };
        assert!((x(&scene) - 0.5).abs() < 0.001);
        let updated = original.replace("= frame.DeltaTime;", "= frame.DeltaTime * 2;");
        std::fs::write(root.join(&source), &updated)?;
        managed_authoring::compile(&root, &source)?;
        bench.build_succeeded();
        let logs = bench.tick(Some(&root), &mut scene, 0.5, 1., false, false, 200, 0);
        assert!(
            logs.iter()
                .any(|(_, m)| m.contains("generation 2 committed")),
            "{logs:?}"
        );
        assert!((x(&scene) - 1.5).abs() < 0.001);
        let bytes = std::fs::read(&build.artifact)?;
        std::fs::write(root.join(&source), "invalid C#")?;
        assert!(managed_authoring::compile(&root, &source).is_err());
        assert_eq!(std::fs::read(&build.artifact)?, bytes);
        std::fs::write(root.join(&source), &updated)?;
        bench.tick(Some(&root), &mut scene, 0.5, 1.5, false, false, 200, 0);
        assert!((x(&scene) - 2.5).abs() < 0.001);
        ProjectManifest::set_script_language(&root, ScriptLanguage::Rust)?;
        let (rust, _) = managed_authoring::create_source(
            &root,
            ProjectManifest::load(&root)?.script_language,
            "MoveProbe",
        )?;
        assert!(rust.ends_with(".rs"));
        assert_eq!(std::fs::read_to_string(root.join(&source))?, updated);
        assert_eq!(std::fs::read(&build.artifact)?, bytes);
        assert_eq!(
            scene
                .entities
                .iter()
                .find(|e| e.id == id)
                .unwrap()
                .script
                .as_ref()
                .unwrap()
                .name,
            "cs:MoveProbe"
        );
        bench.stop();
        Ok(())
    }

    #[test]
    fn debug_worker_suspends_then_delivers_effects_once() {
        let mut script = VisualScript::new();
        let value = script.add_node(ScriptNode::ConstFloat { value: 3.5 });
        let entry = script.add_node(ScriptNode::SetEntityY {
            entity_id: 8,
            y: value,
            next: None,
        });
        script.set_entry(Some(entry));
        let mut control = DebugControl::default();
        control.start(script, None);
        wait(&mut control);
        assert!(control.snapshot.is_some());
        assert!(control.output.is_none());
        control.resume(Command::Continue);
        wait(&mut control);
        assert_eq!(
            control.output.as_ref().unwrap().position_updates,
            vec![EntityYUpdate {
                entity_id: 8,
                y: 3.5
            }]
        );
        assert!(control.command.is_none());
        assert!(control.events.is_none());
    }

    #[test]
    fn debugger_failure_does_not_deliver_effects() {
        let mut control = DebugControl::default();
        control.start(VisualScript::new(), None);
        wait(&mut control);
        assert!(control.status.starts_with("Failed:"));
        assert!(control.snapshot.is_some());
        assert!(control.output.is_none());
    }
}
