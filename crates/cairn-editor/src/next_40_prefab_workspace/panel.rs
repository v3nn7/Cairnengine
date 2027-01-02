//! Native RimGui contents. The caller owns the surrounding window or tab.

use super::{Action, Commit, PrefabWorkspace, Scope, scene::COMPONENTS};
use anyhow::{Context as _, Result, ensure};
use cairn_rimgui::begin_combo;
use cairn_rimgui::{ObjectIcon, eyebrow, hierarchy_row, identity, transform_row};
use cairn_rimgui::{selectable, toggle as checkbox};
use cairn_scene::Scene;
use cairn_scene::prefab_instance::{
    PrefabAsset, PrefabInstance, PrefabNode, PropertyField, PropertyOverride, SpawnedNode,
};
use glam::Vec3;
use rimgui::{
    Col, Context, InputTextFlags, Vec2, Vec4, button, button_ex, collapsing_header_ex, end_combo,
    im_col32, input_text_hint, input_text_multiline, separator, text_colored, text_disabled,
    text_wrapped,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MINT: u32 = im_col32(76, 146, 214, 255);
const AMBER: u32 = im_col32(245, 198, 120, 255);
const ERROR: u32 = im_col32(246, 145, 142, 255);

#[derive(Default)]
pub struct PrefabPanel {
    selection: Option<(u64, u64)>, // (instance, local node)
    overrides: bool,
    filter: String,
    draft: Option<Draft>,
    confirmation: Option<Confirmation>,
    error: Option<String>,
}

struct Draft {
    before: SpawnedNode,
    node: SpawnedNode,
    tags: String,
    properties: String,
    dirty: bool,
}

impl Draft {
    fn new(node: &SpawnedNode) -> Self {
        let mut editable = node.properties.clone();
        editable.remove(COMPONENTS);
        Self {
            before: node.clone(),
            node: node.clone(),
            tags: json!(node.tags).to_string(),
            properties: json!(editable).to_string(),
            dirty: false,
        }
    }

    fn action(&self, instance: u64) -> Result<Action> {
        let mut node = self.node.clone();
        node.tags = serde_json::from_str(&self.tags).context("Tags require a JSON string array")?;
        node.properties =
            serde_json::from_str(&self.properties).context("Properties require a JSON object")?;
        ensure!(
            !node.properties.contains_key(COMPONENTS),
            "Reserved key {COMPONENTS}"
        );
        if let Some(value) = self.before.properties.get(COMPONENTS) {
            node.properties.insert(COMPONENTS.into(), value.clone());
        }
        Ok(Action::Edit {
            instance,
            before: Box::new(self.before.clone()),
            after: Box::new(node),
        })
    }
}

struct Confirmation {
    scope: Scope,
    apply: bool,
    version: u32,
    changes: Vec<PropertyOverride>,
}

impl PrefabPanel {
    pub fn has_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.dirty)
    }

    /// Follow an external hierarchy selection without losing an unfinished edit.
    pub fn select_entity(&mut self, workspace: &PrefabWorkspace, entity: u64) -> bool {
        if self.has_draft() {
            return false;
        }
        for instance in &workspace.instances {
            if let Some(node) = instance.node_by_entity_id(entity) {
                self.select(instance.instance_id, node.prefab_local_id);
                return true;
            }
        }
        false
    }

    fn select(&mut self, instance: u64, local: u64) {
        self.selection = Some((instance, local));
        self.draft = None;
        self.confirmation = None;
        self.error = None;
    }

    /// Draw inside an existing editor window. A returned commit has already passed
    /// validation. The host can install it as a single undoable edit.
    pub fn show(
        &mut self,
        ctx: &mut Context,
        workspace: &PrefabWorkspace,
        scene: &Scene,
    ) -> Option<Commit> {
        ctx.push_id_str(&format!("prefab_workspace_{}", workspace.asset.id));
        let result = self.contents(ctx, workspace);
        ctx.pop_id();
        let action = match result {
            Ok(Some(action)) => action,
            Ok(None) => return None,
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                return None;
            }
        };
        let spawning = matches!(action, Action::Spawn { .. });
        match workspace.prepare(scene, action) {
            Ok(commit) => {
                self.error = None;
                self.draft = None;
                if let Some(next) = &commit {
                    if spawning {
                        self.overrides = false;
                    }
                    self.select_entity(&next.workspace, next.focus_entity);
                }
                commit
            }
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                None
            }
        }
    }

    fn contents(
        &mut self,
        ctx: &mut Context,
        workspace: &PrefabWorkspace,
    ) -> Result<Option<Action>> {
        let asset = &workspace.asset;
        identity(
            ctx,
            &format!("PREFAB   /   v{}", asset.version),
            &asset.name,
            &format!("{} linked", workspace.instances.len()),
            ObjectIcon::Model,
        );
        if let Some(message) = &self.error {
            text_colored(ctx, ERROR, "Could not update prefab");
            text_wrapped(ctx, message);
        }
        let Some(active) = workspace
            .instances
            .iter()
            .find(|i| self.selection.is_some_and(|(id, _)| id == i.instance_id))
            .or_else(|| workspace.instances.first())
        else {
            text_wrapped(
                ctx,
                "Create the first instance of this prefab in the scene.",
            );
            return Ok(button(ctx, "Create instance").then_some(spawn_action()));
        };
        let id = active.instance_id;
        let local = self
            .selection
            .filter(|(instance, _)| *instance == id)
            .map_or(asset.root_local_id, |(_, local)| local);
        let selected = active
            .node_by_local_id(local)
            .context("Selected node is unavailable")?;
        let locked = self.has_draft();
        ctx.begin_disabled(locked);
        let label = |instance: &PrefabInstance| {
            format!(
                "Instance #{}    /    root {}",
                instance.instance_id, instance.root_entity_id
            )
        };
        ctx.set_next_item_width((ctx.get_content_region_avail().x - 74.0).max(48.0));
        if begin_combo(ctx, "##instance", &label(active)) {
            for instance in &workspace.instances {
                if selectable(ctx, &label(instance), instance.instance_id == id) && !locked {
                    self.select(instance.instance_id, local);
                    ctx.close_current_popup();
                }
            }
            end_combo(ctx);
        }
        ctx.same_line_ex(0.0, 6.0);
        let spawn = button_ex(ctx, "+ New", Vec2::new(68.0, 0.0));
        let tab_width = ((ctx.get_content_region_avail().x - 4.0) * 0.5).max(1.0);
        for (tab, title) in [
            (false, "Instance".to_owned()),
            (true, format!("Overrides ({})", active.override_count())),
        ] {
            if tab {
                ctx.same_line_ex(0.0, 4.0);
            }
            if accent_button(ctx, &title, tab_width, self.overrides == tab) && !locked {
                self.overrides = tab;
                self.confirmation = None;
                self.error = None;
            }
        }
        ctx.end_disabled();
        if spawn && !locked {
            return Ok(Some(spawn_action()));
        }
        ctx.spacing();
        ctx.push_id_bytes(&id.to_le_bytes());
        let result = if self.overrides {
            Ok(self.review(ctx, asset, active))
        } else {
            ctx.begin_disabled(locked);
            let chosen = hierarchy(ctx, active, local);
            ctx.end_disabled();
            if let Some(new_local) = chosen
                && !locked
            {
                self.select(id, new_local);
            }
            ctx.push_id_bytes(&selected.instance_entity_id.to_le_bytes());
            let edit = self.editor(ctx, id, selected);
            ctx.pop_id();
            edit
        };
        ctx.pop_id();
        result
    }

    fn editor(
        &mut self,
        ctx: &mut Context,
        instance: u64,
        node: &SpawnedNode,
    ) -> Result<Option<Action>> {
        if self
            .draft
            .as_ref()
            .is_none_or(|d| !d.dirty && d.before != *node)
        {
            self.draft = Some(Draft::new(node));
        }
        let draft = self.draft.as_mut().expect("draft initialized above");
        separator(ctx);
        eyebrow(ctx, "NODE", &format!("Entity #{}", node.instance_entity_id));
        ctx.set_next_item_width(ctx.get_content_region_avail().x);
        draft.dirty |= input_text_hint(ctx, "##name", "Node name", &mut draft.node.name, 256);
        draft.dirty |= checkbox(ctx, "Visible", &mut draft.node.visible);
        ctx.spacing();
        eyebrow(ctx, "LOCAL TRANSFORM", "XYZ");
        let t = &mut draft.node.transform;
        for (label, vector, speed) in [
            ("Position", &mut t.position, 0.05),
            ("Rotation", &mut t.rotation_deg, 0.5),
            ("Scale", &mut t.scale, 0.01),
        ] {
            let mut values = vector.to_array();
            if transform_row(ctx, label, &mut values, speed, 0.0, 0.0) {
                *vector = Vec3::from_array(values);
                draft.dirty = true;
            }
        }
        ctx.spacing();
        eyebrow(ctx, "TAGS", "First tag in scene");
        ctx.set_next_item_width(ctx.get_content_region_avail().x);
        draft.dirty |= input_text_hint(ctx, "##tags", r#"["Untagged"]"#, &mut draft.tags, 4096);
        if collapsing_header_ex(ctx, "Custom properties", false) {
            text_disabled(ctx, "JSON object   /   remove a key to unset it");
            draft.dirty |= input_text_multiline(
                ctx,
                "##properties",
                &mut draft.properties,
                Vec2::new(ctx.get_content_region_avail().x, 86.0),
                65536,
                InputTextFlags::NONE,
            );
        }
        ctx.spacing();
        if draft.dirty {
            let stale = draft.before != *node;
            if stale {
                text_colored(ctx, AMBER, "Node changed. Discard to reload.");
            }
            ctx.begin_disabled(stale);
            let width = (ctx.get_content_region_avail().x - 86.0).max(100.0);
            let update = accent_button(ctx, "Update instance", width, true);
            ctx.end_disabled();
            ctx.same_line();
            if button(ctx, "Discard") {
                self.draft = None;
                self.error = None;
            } else if update && !stale {
                return draft.action(instance).map(Some);
            }
        } else {
            text_disabled(ctx, "Changes stay local until applied to the prefab.");
        }
        Ok(None)
    }

    fn review(
        &mut self,
        ctx: &mut Context,
        asset: &PrefabAsset,
        instance: &PrefabInstance,
    ) -> Option<Action> {
        if instance.overrides.is_empty() {
            self.confirmation = None;
            text_colored(ctx, MINT, "Up to date");
            text_wrapped(ctx, "All nodes match the prefab.");
            return None;
        }
        if let Some(confirm) = &self.confirmation
            && (confirm.version != asset.version || confirm.changes != instance.overrides)
        {
            self.confirmation = None;
            text_colored(ctx, AMBER, "Overrides changed. Review again.");
        }
        eyebrow(ctx, "OVERRIDES", "Prefab  /  Instance");
        ctx.set_next_item_width(ctx.get_content_region_avail().x);
        if input_text_hint(
            ctx,
            "##filter",
            "Filter by node or field...",
            &mut self.filter,
            128,
        ) {
            self.confirmation = None;
        }
        let filter = self.filter.trim().to_lowercase();
        if filter.is_empty()
            && let Some(action) = self.actions(ctx, asset, instance, Scope::All, "all")
        {
            return Some(action);
        }
        let mut found = false;
        for changes in instance
            .overrides
            .chunk_by(|lhs, rhs| lhs.target_local_id == rhs.target_local_id)
        {
            let local = changes[0].target_local_id;
            let source = asset.node(local)?;
            let node = instance.node_by_local_id(local)?;
            let name_match = node.name.to_lowercase().contains(&filter)
                || source.name.to_lowercase().contains(&filter);
            let mut header = false;
            for change in changes {
                let path = change.field.as_path();
                if !name_match && !path.to_lowercase().contains(&filter) {
                    continue;
                }
                found = true;
                if !header {
                    ctx.spacing();
                    separator(ctx);
                    text_colored(
                        ctx,
                        MINT,
                        &format!("Entity #{}   /   {}", node.instance_entity_id, node.name),
                    );
                    if changes.len() > 1
                        && filter.is_empty()
                        && let Some(action) =
                            self.actions(ctx, asset, instance, Scope::Node(local), "node")
                    {
                        return Some(action);
                    }
                    header = true;
                }
                text_colored(ctx, AMBER, &path);
                let original = source_value(source, &change.field);
                text_wrapped(
                    ctx,
                    &format!(
                        "{}   ->   {}",
                        display(&change.field, original.as_ref()),
                        display(&change.field, change.value.as_ref())
                    ),
                );
                if let Some(action) = self.actions(
                    ctx,
                    asset,
                    instance,
                    Scope::Field(local, change.field.clone()),
                    "field",
                ) {
                    return Some(action);
                }
            }
        }
        if !found {
            text_disabled(ctx, "No matching overrides");
        }
        None
    }

    fn actions(
        &mut self,
        ctx: &mut Context,
        asset: &PrefabAsset,
        instance: &PrefabInstance,
        scope: Scope,
        label: &str,
    ) -> Option<Action> {
        ctx.push_id_bytes(format!("{scope:?}").as_bytes());
        let mut result = None;
        let width = ((ctx.get_content_region_avail().x - 6.0) * 0.5).max(1.0);
        if let Some(pending) = self.confirmation.as_ref().filter(|c| c.scope == scope) {
            let count = pending.changes.iter().filter(|c| scope.matches(c)).count();
            let apply = pending.apply;
            let noun = if count == 1 { "override" } else { "overrides" };
            let prompt = if apply {
                format!("Apply {count} {noun} to the prefab and update linked instances?")
            } else {
                format!("Discard {count} local {noun} and restore prefab values?")
            };
            text_wrapped(ctx, &prompt);
            if pending.changes.iter().any(|change| {
                scope.matches(change)
                    && change.target_local_id == asset.root_local_id
                    && change.field == PropertyField::Position
            }) {
                text_colored(ctx, AMBER, "Includes the root position.");
            }
            if accent_button(ctx, "Confirm", width, true) {
                let instance = instance.instance_id;
                result = Some(if apply {
                    Action::Apply { instance, scope }
                } else {
                    Action::Revert { instance, scope }
                });
                self.confirmation = None;
            }
            ctx.same_line_ex(0.0, 6.0);
            if button_ex(ctx, "Cancel", Vec2::new(width, 26.0)) {
                self.confirmation = None;
            }
        } else {
            let apply = accent_button(ctx, &format!("Apply {label}"), width, true);
            ctx.same_line_ex(0.0, 6.0);
            let revert = button_ex(ctx, &format!("Revert {label}"), Vec2::new(width, 26.0));
            if apply || revert {
                self.confirmation = Some(Confirmation {
                    scope,
                    apply,
                    version: asset.version,
                    changes: instance.overrides.clone(),
                });
            }
        }
        ctx.pop_id();
        result
    }
}

fn accent_button(ctx: &mut Context, label: &str, width: f32, accent: bool) -> bool {
    if accent {
        ctx.push_style_color(Col::Button, Vec4::new(0.12, 0.28, 0.25, 1.0));
    }
    let pressed = button_ex(ctx, label, Vec2::new(width, 26.0));
    if accent {
        ctx.pop_style_color(1);
    }
    pressed
}

fn spawn_action() -> Action {
    Action::Spawn {
        parent: None,
        offset: Vec3::ZERO,
    }
}

fn hierarchy(ctx: &mut Context, instance: &PrefabInstance, local: u64) -> Option<u64> {
    let mut children = BTreeMap::<_, Vec<_>>::new();
    let mut counts = BTreeMap::new();
    for node in &instance.nodes {
        children
            .entry(node.parent_entity_id)
            .or_default()
            .push(node);
    }
    for ov in &instance.overrides {
        *counts.entry(ov.target_local_id).or_insert(0usize) += 1;
    }
    let count = instance.nodes.len();
    let detail = if count == 1 {
        "1 node".to_owned()
    } else {
        format!("{count} nodes")
    };
    eyebrow(ctx, "HIERARCHY", &detail);
    let mut stack = vec![(instance.node_by_entity_id(instance.root_entity_id)?, 0usize)];
    let mut picked = None;
    let scroll = instance.nodes.len() > 5;
    if !scroll || ctx.begin_child("##tree", Vec2::new(0.0, 158.0)) {
        while let Some((node, level)) = stack.pop() {
            let id = node.prefab_local_id;
            let indent = (level.min(7) as f32 * 13.0).min(ctx.get_content_region_avail().x * 0.4);
            if indent > 0.0 {
                ctx.indent(indent);
            }
            let label = match counts.get(&id) {
                Some(count) => format!("{}    +{count}", node.name),
                None => node.name.clone(),
            };
            if hierarchy_row(
                ctx,
                id,
                &label,
                ObjectIcon::Empty,
                id == local,
                !node.visible,
            ) {
                picked = Some(id);
            }
            if indent > 0.0 {
                ctx.unindent(indent);
            }
            if let Some(nodes) = children.get(&Some(node.instance_entity_id)) {
                stack.extend(nodes.iter().rev().map(|n| (*n, level + 1)));
            }
        }
    }
    if scroll {
        ctx.end_child();
    }
    picked
}

fn source_value(source: &PrefabNode, field: &PropertyField) -> Option<Value> {
    Some(match field {
        PropertyField::Name => json!(source.name),
        PropertyField::Position => json!(source.transform.position),
        PropertyField::RotationDeg => json!(source.transform.rotation_deg),
        PropertyField::Scale => json!(source.transform.scale),
        PropertyField::Visible => json!(source.visible),
        PropertyField::Tags => json!(source.tags),
        PropertyField::Property(key) => return source.properties.get(key).cloned(),
    })
}

fn display(field: &PropertyField, value: Option<&Value>) -> String {
    let Some(value) = value else {
        return "<absent>".to_owned();
    };
    // serde_json::Value promotes f32 to f64. Show the same precision as the actual transform.
    if matches!(
        field,
        PropertyField::Position | PropertyField::RotationDeg | PropertyField::Scale
    ) && let Ok([x, y, z]) = serde_json::from_value::<[f32; 3]>(value.clone())
    {
        return format!("[{x}, {y}, {z}]");
    }
    value.to_string()
}
