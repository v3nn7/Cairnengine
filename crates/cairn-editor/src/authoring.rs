//! Native authoring tabs. Graph drafts are independent of saved Scene data;
//! only explicit Apply/Run/Prefab commits edit the scene, through host history.
use super::block_editor::BlockEditor;
use super::{
    EditorState, LogLevel, next_40_prefab_workspace as prefab, next_43_material_graph as mat,
    next_45_visual_graph as vis,
};
use anyhow::{Context as _, Result, ensure};
use cairn_components::comp_blocks::BlocksComponent;
use cairn_scene::{
    MaterialGraph, NodeId, Scene,
    prefab_instance::{PrefabAsset, PrefabInstance},
};
use cairn_script_core::visual_script::{ScriptNodeId, VisualScript, VisualScriptOutput};
use rimgui::{
    Context, Vec2, button, im_col32, separator, text_colored, text_disabled, text_wrapped,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub(super) enum Tab {
    Prefab,
    Material,
    Visual,
}
#[derive(Default)]
pub(super) enum Action {
    #[default]
    None,
    PrefabSession(prefab::PrefabWorkspace),
    PrefabCommit(Box<prefab::Commit>),
    Material(u64),
    Run(VisualScriptOutput),
    /// New block scripts of an entity; `None` removes them.
    Blocks(u64, Option<BlocksComponent>),
}
type Workspace = Option<prefab::PrefabWorkspace>;
#[derive(Default)]
pub(super) struct Authoring {
    workspace: Workspace,
    panel: prefab::PrefabPanel,
    undo: Vec<Workspace>,
    redo: Vec<Workspace>,
    material: Option<mat::Editor>,
    material_target: Option<u64>,
    visual: Option<vis::VisualGraph>,
    blocks: BlockEditor,
    node_graph: bool,
    message: Option<String>,
    last_selection: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct PrefabFile {
    version: u32,
    asset: PrefabAsset,
    instances: Vec<PrefabInstance>,
}
#[derive(Serialize, Deserialize)]
struct MaterialFile {
    version: u32,
    graph: MaterialGraph,
    ids: Vec<NodeId>,
}
#[derive(Serialize, Deserialize)]
struct VisualFile {
    version: u32,
    script: VisualScript,
    positions: BTreeMap<ScriptNodeId, [f32; 2]>,
}

fn sidecar(root: Option<&Path>, scene: Option<&Path>, name: &str) -> Result<PathBuf> {
    let root = root
        .context("Open a project before using authoring files")?
        .canonicalize()?;
    let scene = scene.context("Open a valid scene first")?.canonicalize()?;
    ensure!(
        scene.is_file() && scene.starts_with(&root),
        "The active scene is not a saved project file"
    );
    let file = scene
        .file_name()
        .context("Scene filename missing")?
        .to_string_lossy();
    let path = scene.with_file_name(format!("{file}.{name}.json"));
    match std::fs::symlink_metadata(&path) {
        Ok(m) => {
            ensure!(
                m.is_file() && !m.file_type().is_symlink(),
                "Authoring file is not a plain file"
            );
            ensure!(
                path.canonicalize()?.starts_with(&root),
                "Authoring file outside project"
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(path)
}

const MAX_DOCUMENT: u64 = 32 * 1024 * 1024;
fn read<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T> {
    ensure!(
        std::fs::metadata(p)?.len() <= MAX_DOCUMENT,
        "Authoring file exceeds 32 MiB"
    );
    Ok(serde_json::from_slice(&std::fs::read(p)?)?)
}
fn write<T: Serialize>(path: &Path, data: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(data)?;
    ensure!(
        (bytes.len() as u64) <= MAX_DOCUMENT,
        "Authoring file exceeds 32 MiB"
    );
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let tmp = path.with_extension(format!("json.{}.{}.tmp", std::process::id(), nonce));
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)?;
    let result = (|| -> Result<()> {
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

impl Authoring {
    #[cfg(test)]
    pub(super) fn push_undo(&mut self) {
        self.push_undo_with_limit(50);
    }
    pub(super) fn push_undo_with_limit(&mut self, limit: usize) {
        self.undo.push(self.workspace.clone());
        let remove = self.undo.len().saturating_sub(limit);
        self.undo.drain(..remove);
        self.redo.clear();
    }
    pub(super) fn undo(&mut self) {
        self.redo.push(self.workspace.clone());
        self.workspace = self.undo.pop().unwrap_or(None);
        self.clear_drafts();
    }
    pub(super) fn redo(&mut self) {
        self.undo.push(self.workspace.clone());
        self.workspace = self.redo.pop().unwrap_or(None);
        self.clear_drafts();
    }
    pub(super) fn clear_drafts(&mut self) {
        self.panel = Default::default();
        self.material = None;
        self.material_target = None;
        self.last_selection = None;
        self.message = None;
    }
    pub(super) fn on_scene_changed(&mut self) {
        self.workspace = None;
        self.visual = None;
        self.clear_drafts();
    }
    pub(super) fn reset(&mut self) {
        *self = Default::default();
    }
    fn report<T>(&mut self, result: Result<T>, ok: &str) -> Option<T> {
        match result {
            Ok(value) => {
                self.message = Some(ok.into());
                Some(value)
            }
            Err(e) => {
                self.message = Some(format!("Error: {e:#}"));
                None
            }
        }
    }
    pub(super) fn show(
        &mut self,
        ctx: &mut Context,
        tab: Tab,
        scene: &Scene,
        selected: Option<u64>,
        (root, doc): (Option<&Path>, Option<&Path>),
        editable: bool,
    ) -> Action {
        if !editable {
            text_disabled(
                ctx,
                "Stop Play and open a valid scene before editing graphs or prefabs.",
            );
            return Action::None;
        }
        ctx.push_id_str("authoring_workspace");
        let action = match tab {
            Tab::Prefab => self.prefab(ctx, scene, selected, root, doc),
            Tab::Material => self.material(ctx, scene, selected, root, doc),
            Tab::Visual => self.scripting(ctx, scene, selected, root, doc),
        };
        ctx.pop_id();
        action
    }
    fn notice(&self, ctx: &mut Context) {
        if let Some(message) = &self.message {
            text_colored(
                ctx,
                if message.starts_with("Error:") {
                    im_col32(246, 145, 142, 255)
                } else {
                    im_col32(125, 224, 194, 255)
                },
                message,
            );
        }
    }
    fn prefab(
        &mut self,
        ctx: &mut Context,
        scene: &Scene,
        selected: Option<u64>,
        root: Option<&Path>,
        doc: Option<&Path>,
    ) -> Action {
        cairn_rimgui::eyebrow(ctx, "PREFAB WORKSPACE", "Scene-local bindings");
        if button(ctx, "Capture selection") {
            let r = selected
                .context("Select an object in Hierarchy")
                .and_then(|id| prefab::PrefabWorkspace::capture(scene, id, id));
            if let Some(w) = self.report(
                r,
                "Captured selected hierarchy. Save scene and workspace to keep bindings.",
            ) {
                return Action::PrefabSession(w);
            }
        }
        ctx.same_line();
        if button(ctx, "Open workspace") {
            let r = (|| {
                let path = sidecar(root, doc, "prefab")?;
                let file: PrefabFile = read(&path)?;
                ensure!(file.version == 1, "Unknown workspace version");
                prefab::PrefabWorkspace::open(file.asset, file.instances)?.refreshed(scene)
            })();
            if let Some(w) = self.report(r, "Opened saved workspace") {
                return Action::PrefabSession(w);
            }
        }
        ctx.same_line();
        if button(ctx, "Save workspace") {
            let r = (|| {
                let path = sidecar(root, doc, "prefab")?;
                let w = self
                    .workspace
                    .as_ref()
                    .context("Capture or open a workspace")?
                    .refreshed(scene)?;
                let saved = Scene::load(doc.context("Save the scene first")?)?;
                ensure!(
                    w.refreshed(&saved)? == w,
                    "Save matching scene changes with Ctrl+S before saving the workspace"
                );
                if path.exists() {
                    let old: PrefabFile = read(&path)?;
                    ensure!(old.version == 1, "Unknown workspace version");
                }
                write(
                    &path,
                    &PrefabFile {
                        version: 1,
                        asset: w.asset().clone(),
                        instances: w.instances().to_vec(),
                    },
                )
            })();
            self.report(r, "Workspace saved with matching scene bindings.");
        }
        text_disabled(
            ctx,
            "Capture a subtree, spawn linked instances, edit and propagate supported properties. Save the scene with Ctrl+S before Save workspace.",
        );
        self.notice(ctx);
        separator(ctx);
        if self.workspace.is_none() {
            text_wrapped(
                ctx,
                "Select a hierarchy object and Capture selection, or open this scene's saved workspace.",
            );
            return Action::None;
        }
        let refreshed = self.workspace.as_ref().unwrap().refreshed(scene);
        let w = match refreshed {
            Ok(w) => w,
            Err(e) => {
                text_wrapped(
                    ctx,
                    &format!(
                        "Workspace cannot reconcile with current scene: {e:#}. Undo the deletion/reparenting, or capture a new subtree."
                    ),
                );
                return Action::None;
            }
        };
        self.workspace = Some(w);
        let w = self.workspace.as_ref().unwrap();
        if self.last_selection != selected
            && let Some(id) = selected
            && self.panel.select_entity(w, id)
        {
            self.last_selection = selected;
        }
        if let Some(commit) = self.panel.show(ctx, w, scene) {
            return Action::PrefabCommit(Box::new(commit));
        }
        Action::None
    }

    fn material(
        &mut self,
        ctx: &mut Context,
        scene: &Scene,
        selected: Option<u64>,
        root: Option<&Path>,
        doc: Option<&Path>,
    ) -> Action {
        cairn_rimgui::eyebrow(ctx, "MATERIAL GRAPH", "Apply bakes PBR factors");
        let Some(entity) = selected.and_then(|id| scene.entities.iter().find(|e| e.id == id))
        else {
            text_disabled(ctx, "Select a built-in mesh in Hierarchy.");
            return Action::None;
        };
        if !entity.has_mesh_renderer || entity.mesh_path.is_some() {
            text_wrapped(
                ctx,
                "Material Graph edits built-in mesh renderer factors. Imported GLB materials remain unchanged.",
            );
            return Action::None;
        }
        if self.material_target != Some(entity.id) {
            // Preserve a draft for its original object rather than silently dropping it.
            if self.material.is_some() {
                text_wrapped(
                    ctx,
                    "A material draft is open for a different object. Save it before changing selection or explicitly rebuild for this object.",
                );
            } else if let Some(draft) =
                self.report(mat::Editor::new(entity), "New graph from selected object")
            {
                self.material = Some(draft);
                self.material_target = Some(entity.id);
            }
        }
        if button(ctx, "Rebuild from selection")
            && let Some(d) = self.report(
                mat::Editor::new(entity),
                "Rebuilt graph from current object",
            )
        {
            self.material = Some(d);
            self.material_target = Some(entity.id);
        }
        ctx.same_line();
        if button(ctx, "Open graph") {
            let r = (|| {
                let p = sidecar(root, doc, &format!("material-{}", entity.id))?;
                let f: MaterialFile = read(&p)?;
                ensure!(f.version == 1, "Unknown graph version");
                mat::Editor::from_graph(entity, f.graph, &f.ids)
            })();
            if let Some(d) = self.report(r, "Opened material graph") {
                self.material = Some(d);
                self.material_target = Some(entity.id);
            }
        }
        ctx.same_line();
        if button(ctx, "Save graph") {
            let r = (|| {
                let id = self.material_target.context("No material target")?;
                let d = self.material.as_ref().context("No material graph")?;
                let p = sidecar(root, doc, &format!("material-{id}"))?;
                if p.exists() {
                    let old: MaterialFile = read(&p)?;
                    ensure!(old.version == 1, "Unknown graph version");
                }
                write(
                    &p,
                    &MaterialFile {
                        version: 1,
                        graph: d.graph().clone(),
                        ids: d.node_ids(),
                    },
                )
            })();
            self.report(
                r,
                "Graph saved. Apply + Ctrl+S writes the PBR result to the scene.",
            );
        }
        self.notice(ctx);
        separator(ctx);
        if self.material_target == Some(entity.id)
            && let Some(d) = self.material.as_mut()
            && d.show(ctx)
            && d.would_change(entity)
        {
            return Action::Material(entity.id);
        }
        Action::None
    }
    fn scripting(
        &mut self,
        ctx: &mut Context,
        scene: &Scene,
        selected: Option<u64>,
        root: Option<&Path>,
        doc: Option<&Path>,
    ) -> Action {
        for (i, (label, graph)) in [("Blocks", false), ("Node graph", true)]
            .into_iter()
            .enumerate()
        {
            if i > 0 {
                ctx.same_line();
            }
            let active = self.node_graph == graph;
            if active {
                ctx.push_style_color(
                    rimgui::Col::Button,
                    rimgui::Vec4::new(0.13, 0.31, 0.26, 1.0),
                );
            }
            if button(ctx, &format!("{label}##visual_mode")) {
                self.node_graph = graph;
            }
            if active {
                ctx.pop_style_color(1);
            }
        }
        if self.node_graph {
            return self.visual(ctx, root, doc);
        }
        ctx.same_line();
        let Some(entity) = selected.and_then(|id| scene.entities.iter().find(|e| e.id == id))
        else {
            text_disabled(ctx, "Select an object in Hierarchy to give it blocks.");
            return Action::None;
        };
        let own = entity.blocks.clone().unwrap_or_default();
        text_disabled(
            ctx,
            &format!(
                "Scripts of '{}'. They run in Play and in the Player.",
                entity.name
            ),
        );
        if entity.blocks.is_some() {
            ctx.same_line();
            if rimgui::small_button(ctx, "Remove all##blocks") {
                return Action::Blocks(entity.id, None);
            }
        }
        let mut names: Vec<String> = Vec::new();
        for e in scene.entities.iter().filter(|e| e.id != entity.id) {
            if !names.contains(&e.name) {
                names.push(e.name.clone());
            }
        }
        match self.blocks.show(ctx, entity.id, &own, &names) {
            Some(next) => Action::Blocks(entity.id, Some(next)),
            None => Action::None,
        }
    }
    fn visual(&mut self, ctx: &mut Context, root: Option<&Path>, doc: Option<&Path>) -> Action {
        cairn_rimgui::eyebrow(ctx, "VISUAL SCRIPT", "Explicit edit-scene execution");
        if self.visual.is_none() {
            self.visual = Some(vis::VisualGraph::new(VisualScript::new()));
        }
        if button(ctx, "Open script") {
            let r = (|| {
                let p = sidecar(root, doc, "visual")?;
                let f: VisualFile = read(&p)?;
                ensure!(f.version == 1, "Unknown visual graph version");
                let mut g = vis::VisualGraph::new(f.script);
                for (id, [x, y]) in f.positions {
                    g.set_position(id, Vec2::new(x, y))?;
                }
                Ok(g)
            })();
            if let Some(g) = self.report(r, "Opened visual graph") {
                self.visual = Some(g);
            }
        }
        ctx.same_line();
        if button(ctx, "Save script") {
            let r = (|| {
                let g = self.visual.as_ref().context("No script")?;
                let p = sidecar(root, doc, "visual")?;
                if p.exists() {
                    let old: VisualFile = read(&p)?;
                    ensure!(old.version == 1, "Unknown visual graph version");
                }
                let positions = g
                    .script()
                    .nodes()
                    .keys()
                    .filter_map(|&id| g.position(id).map(|p| (id, [p.x, p.y])))
                    .collect();
                write(
                    &p,
                    &VisualFile {
                        version: 1,
                        script: g.script().clone(),
                        positions,
                    },
                )
            })();
            self.report(r, "Saved script and node positions.");
        }
        ctx.same_line();
        if button(ctx, "Run on scene") {
            let result = self
                .visual
                .as_ref()
                .unwrap()
                .script()
                .execute()
                .map_err(anyhow::Error::from);
            if let Some(out) = self.report(result, "Executed graph; applying valid entity updates")
            {
                return Action::Run(out);
            }
        }
        text_disabled(
            ctx,
            "Set entry, connect flow and values, then Run. Scene changes are undoable; script is saved separately.",
        );
        self.notice(ctx);
        separator(ctx);
        if let Some(v) = &mut self.visual {
            let _ = v.show(ctx);
        }
        Action::None
    }
}

impl Action {
    pub(super) fn apply(self, state: &mut EditorState) {
        if state.is_playing || state.document.active.is_none() {
            return;
        }
        match self {
            Self::None => {}
            Self::PrefabSession(w) => {
                state.push_undo();
                state.authoring.workspace = Some(w);
                state.authoring.panel = Default::default();
                state.authoring.last_selection = None;
            }
            Self::PrefabCommit(commit) => {
                state.push_undo();
                state.scene = commit.scene;
                state.authoring.workspace = Some(commit.workspace);
                state.selected_entity_id = Some(commit.focus_entity);
                state.authoring.last_selection = Some(commit.focus_entity);
            }
            Self::Material(id) => {
                if let Some(i) = state.scene.entities.iter().position(|e| e.id == id)
                    && state
                        .authoring
                        .material
                        .as_ref()
                        .is_some_and(|d| d.would_change(&state.scene.entities[i]))
                {
                    state.push_undo();
                    if let Some(d) = state.authoring.material.as_ref() {
                        d.apply_to(&mut state.scene.entities[i]);
                    }
                    state.log(
                        LogLevel::Ok,
                        "Applied baked material graph to selected mesh.",
                    );
                }
            }
            Self::Blocks(id, blocks) => {
                if state.scene.entities.iter().any(|e| e.id == id) {
                    state.push_undo();
                    let blocks = blocks.filter(|b| !b.stacks.is_empty());
                    let entity = state.scene.entities.iter_mut().find(|e| e.id == id);
                    entity.expect("just found").blocks = blocks;
                }
            }
            Self::Run(out) => {
                // Validate all graph outputs before editing, or keep scene intact.
                if out.position_updates.iter().any(|u| {
                    !u.y.is_finite() || !state.scene.entities.iter().any(|e| e.id == u.entity_id)
                }) {
                    state.log(LogLevel::Warn,"Visual graph output contains a missing entity or non-finite value. Nothing applied.");
                    return;
                }
                if out.position_updates.iter().any(|u| {
                    state
                        .scene
                        .entities
                        .iter()
                        .find(|e| e.id == u.entity_id)
                        .is_some_and(|e| e.position.y != u.y)
                }) {
                    state.push_undo();
                    for u in out.position_updates {
                        if let Some(e) = state
                            .scene
                            .entities
                            .iter_mut()
                            .find(|e| e.id == u.entity_id)
                        {
                            e.position.y = u.y;
                        }
                    }
                }
                for message in out.logs {
                    state.log(LogLevel::Info, format!("Visual graph: {message}"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "cairn-authoring-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn sidecar_scoped_to_scene_and_project() {
        let a = Scratch::new();
        let b = Scratch::new();
        let scene = a.0.join("scene.cairn");
        std::fs::write(&scene, "{}").unwrap();
        let other = b.0.join("scene.cairn");
        std::fs::write(&other, "{}").unwrap();
        let path = sidecar(Some(&a.0), Some(&scene), "visual").unwrap();
        assert_eq!(path.file_name().unwrap(), "scene.cairn.visual.json");
        assert!(sidecar(Some(&a.0), Some(&other), "visual").is_err());
    }
    #[test]
    fn visual_roundtrip_and_replacement() {
        let a = Scratch::new();
        let p = a.0.join("visual.json");
        let file = VisualFile {
            version: 1,
            script: VisualScript::new(),
            positions: BTreeMap::new(),
        };
        write(&p, &file).unwrap();
        let restored: VisualFile = read(&p).unwrap();
        assert_eq!(restored.script, file.script);
        assert_eq!(restored.version, 1);
        write(&p, &file).unwrap();
        assert_eq!(std::fs::read_dir(&a.0).unwrap().count(), 1);
    }
    #[test]
    fn workspace_history_matches_scene_history_limit() {
        let mut a = Authoring::default();
        for _ in 0..60 {
            a.push_undo();
        }
        assert_eq!(a.undo.len(), 50);
        a.undo();
        assert_eq!(a.redo.len(), 1);
        assert_eq!(a.undo.len(), 49);
        a.redo();
        assert!(a.redo.is_empty());
        assert_eq!(a.undo.len(), 50);
        a.undo();
        a.push_undo();
        assert!(a.redo.is_empty());
    }
}
