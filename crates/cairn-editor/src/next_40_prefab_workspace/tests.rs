use super::*;
use cairn_scene::{
    MeshKind,
    prefab_instance::{PrefabNode, PropertyField as Field},
};
use rimgui::{Cond, Context, MouseButton, Vec2, WindowFlags, build_builtin_font_atlas};
use serde_json::{Value, json};

fn fixture() -> (Scene, PrefabWorkspace, u64, u64) {
    let mut scene = Scene::default_demo();
    let parent = scene.add_empty("Set", None);
    let root = scene.add_empty("Lantern", Some(parent));
    let child = scene.add_entity_with_mesh("Glass", Vec3::Y, MeshKind::Cube, Some(root));
    let entity = scene.entities.iter_mut().find(|e| e.id == child).unwrap();
    entity.color = [0.8, 0.4, 0.1];
    entity.extra_components.push("glow".into());
    let workspace = PrefabWorkspace::capture(&scene, root, 33).unwrap();
    (scene, workspace, root, child)
}

fn edit(
    doc: &PrefabWorkspace,
    index: usize,
    local: u64,
    change: impl FnOnce(&mut SpawnedNode),
) -> Action {
    let instance = &doc.instances()[index];
    let before = instance.node_by_local_id(local).unwrap().clone();
    let mut after = before.clone();
    change(&mut after);
    Action::Edit {
        instance: instance.instance_id,
        before: Box::new(before),
        after: Box::new(after),
    }
}

fn commit(doc: &mut PrefabWorkspace, scene: &mut Scene, action: Action) -> u64 {
    let next = doc.prepare(scene, action).unwrap().unwrap();
    *doc = next.workspace;
    *scene = next.scene;
    next.focus_entity
}

#[test]
fn captures_native_components_and_spawns_with_scene_ids() {
    let (mut scene, mut doc, root, child) = fixture();
    assert_eq!(doc.asset().node(root).unwrap().parent_local_id, None);
    let new_root = commit(
        &mut doc,
        &mut scene,
        Action::Spawn {
            parent: Some(root),
            offset: Vec3::X,
        },
    );
    let new_child = scene.children_of(Some(new_root))[0];
    let copy = scene.entities.iter().find(|e| e.id == new_child).unwrap();
    assert_eq!(copy.color, [0.8, 0.4, 0.1]);
    assert_eq!(copy.extra_components, ["glow"]);
    assert_eq!(
        doc.instances()[1]
            .node_by_local_id(child)
            .unwrap()
            .instance_entity_id,
        new_child
    );
    assert_eq!(
        doc.instances()[1]
            .node_by_local_id(root)
            .unwrap()
            .parent_entity_id,
        Some(root)
    );
    assert!(doc.instances()[1].has_override(root, &Field::Position));
    let later = scene.add_empty("Later", None);
    assert!(later > new_child);
    assert_eq!(doc.refreshed(&scene).unwrap(), doc);
}

#[test]
fn applies_a_field_and_a_node_without_erasing_sibling_overrides() {
    let (mut scene, mut doc, root, child) = fixture();
    for _ in 0..2 {
        commit(
            &mut doc,
            &mut scene,
            Action::Spawn {
                parent: None,
                offset: Vec3::ZERO,
            },
        );
    }
    let peer = edit(&doc, 1, child, |n| n.name = "Frost".into());
    commit(&mut doc, &mut scene, peer);
    let source = edit(&doc, 0, child, |n| {
        n.name = "Glass A".into();
        n.visible = false;
        n.tags = vec!["Light".into(), "Night".into()];
    });
    commit(&mut doc, &mut scene, source);
    let root_edit = edit(&doc, 0, root, |n| n.transform.rotation_deg = Vec3::Z * 25.0);
    commit(&mut doc, &mut scene, root_edit);

    commit(
        &mut doc,
        &mut scene,
        Action::Apply {
            instance: 1,
            scope: Scope::Field(child, Field::Name),
        },
    );
    assert_eq!(doc.asset().version, 2);
    assert_eq!(
        doc.instances()[1].node_by_local_id(child).unwrap().name,
        "Frost"
    );
    assert_eq!(
        doc.instances()[2].node_by_local_id(child).unwrap().name,
        "Glass A"
    );
    assert!(doc.instances()[2].node_by_local_id(child).unwrap().visible);
    commit(
        &mut doc,
        &mut scene,
        Action::Apply {
            instance: 1,
            scope: Scope::Node(child),
        },
    );
    assert!(doc.instances().iter().all(|i| i.base_version == 3));
    assert_eq!(doc.instances()[0].override_count(), 1);
    assert_eq!(doc.instances()[1].override_count(), 1);
    assert_eq!(doc.instances()[2].override_count(), 0);
    let other = doc.instances()[2].node_by_local_id(child).unwrap();
    let target = scene
        .entities
        .iter()
        .find(|e| e.id == other.instance_entity_id)
        .unwrap();
    assert!(!target.visible);
    assert_eq!(target.tag, "Light");
    assert_eq!(other.tags, ["Light", "Night"]);
    assert_eq!(doc.refreshed(&scene).unwrap(), doc);
    commit(
        &mut doc,
        &mut scene,
        Action::Revert {
            instance: 2,
            scope: Scope::Node(child),
        },
    );
    assert_eq!(
        doc.instances()[1].node_by_local_id(child).unwrap().name,
        "Glass A"
    );
    commit(
        &mut doc,
        &mut scene,
        Action::Revert {
            instance: 1,
            scope: Scope::All,
        },
    );
    assert_eq!(doc.asset().version, 3);
    assert_eq!(doc.instances()[0].override_count(), 0);
}

#[test]
fn custom_property_null_removal_and_cached_diffs_round_trip() {
    let (mut scene, mut doc, root, _) = fixture();
    let change = edit(&doc, 0, root, |n| {
        n.properties.insert("tint".into(), Value::Null);
        n.properties.insert("damage".into(), json!(7));
    });
    let next = doc.prepare(&scene, change).unwrap().unwrap();
    assert!(!next.scene_changed && !next.asset_changed);
    doc = next.workspace;
    commit(
        &mut doc,
        &mut scene,
        Action::Apply {
            instance: 1,
            scope: Scope::All,
        },
    );
    let change = edit(&doc, 0, root, |n| {
        n.properties.remove("tint");
        n.properties.insert("damage".into(), Value::Null);
    });
    commit(&mut doc, &mut scene, change);
    let asset = PrefabAsset::from_json(&doc.asset().to_json().unwrap()).unwrap();
    let instances = serde_json::from_str(&serde_json::to_string(doc.instances()).unwrap()).unwrap();
    doc = PrefabWorkspace::open(asset, instances).unwrap();
    assert_eq!(doc.instances()[0].overrides[0].value, Some(Value::Null));
    assert_eq!(doc.instances()[0].overrides[1].value, None);
    commit(
        &mut doc,
        &mut scene,
        Action::Revert {
            instance: 1,
            scope: Scope::Field(root, Field::Property("damage".into())),
        },
    );
    commit(
        &mut doc,
        &mut scene,
        Action::Apply {
            instance: 1,
            scope: Scope::All,
        },
    );
    let props = &doc.asset().node(root).unwrap().properties;
    assert_eq!(props["damage"], json!(7));
    assert!(!props.contains_key("tint"));
    assert_eq!(doc.asset().version, 3);
}

#[test]
fn stale_drafts_external_changes_and_broken_links_do_not_overwrite_the_scene() {
    let (mut scene, doc, _, child) = fixture();
    let draft = edit(&doc, 0, child, |n| n.visible = false);
    let external = scene.entities.iter_mut().find(|e| e.id == child).unwrap();
    external.position = Vec3::X;
    external.color = [1.0, 0.0, 0.0];
    let original = serde_json::to_value(&scene).unwrap();
    assert!(doc.prepare(&scene, draft).is_err());
    let mut synced = doc.refreshed(&scene).unwrap();
    assert!(
        synced
            .prepare(&scene, edit(&doc, 0, child, |n| n.visible = false))
            .is_err()
    );
    assert_eq!(serde_json::to_value(&scene).unwrap(), original);
    commit(
        &mut synced,
        &mut scene,
        Action::Revert {
            instance: 1,
            scope: Scope::All,
        },
    );
    let result = scene.entities.iter().find(|e| e.id == child).unwrap();
    assert_eq!(result.position, Vec3::Y);
    assert_eq!(result.color, [1.0, 0.0, 0.0]);
    scene.delete_entity_recursive(child);
    assert!(synced.refreshed(&scene).is_err());
}

#[test]
fn rejects_invalid_mappings_values_and_revision_overflow() {
    let (scene, doc, root, _) = fixture();
    let mut invalid = doc.instances.clone();
    invalid[0].nodes.pop();
    assert!(PrefabWorkspace::open(doc.asset.clone(), invalid).is_err());
    let mut stale = doc.instances.clone();
    stale[0].base_version += 1;
    assert!(PrefabWorkspace::open(doc.asset.clone(), stale).is_err());
    let invalid = edit(&doc, 0, root, |n| n.transform.scale.x = f32::NAN);
    assert!(doc.prepare(&scene, invalid).is_err());
    let invalid = edit(&doc, 0, root, |n| n.instance_entity_id = 999);
    assert!(doc.prepare(&scene, invalid).is_err());
    let noop = Action::Apply {
        instance: 1,
        scope: Scope::All,
    };
    assert!(doc.prepare(&scene, noop).unwrap().is_none());
    let mut staged = doc
        .prepare(&scene, edit(&doc, 0, root, |n| n.visible = false))
        .unwrap()
        .unwrap();
    staged.workspace.asset.version = u32::MAX;
    staged.workspace.instances[0].base_version = u32::MAX;
    assert!(
        staged
            .workspace
            .prepare(
                &staged.scene,
                Action::Apply {
                    instance: 1,
                    scope: Scope::All
                }
            )
            .is_err()
    );
    assert!(doc.instances()[0].node_by_local_id(root).unwrap().visible);
}

#[test]
fn a_plain_asset_can_spawn_and_a_bad_template_rolls_back() {
    let scene = Scene::default_demo();
    let asset = PrefabAsset::single(1, "Marker", PrefabNode::new(12, "Anchor", None)).unwrap();
    let doc = PrefabWorkspace::open(asset.clone(), vec![]).unwrap();
    let spawn = || Action::Spawn {
        parent: None,
        offset: Vec3::ZERO,
    };
    let next = doc.prepare(&scene, spawn()).unwrap().unwrap();
    assert!(next.scene_changed && !next.asset_changed);
    assert_eq!(next.scene.entities.last().unwrap().name, "Anchor");
    let mut invalid = asset;
    invalid.nodes[0]
        .properties
        .insert(super::scene::COMPONENTS.into(), json!("invalid"));
    let invalid = PrefabWorkspace::open(invalid, vec![]).unwrap();
    assert!(invalid.prepare(&scene, spawn()).is_err());
    let again = doc.prepare(&scene, spawn()).unwrap().unwrap();
    assert_eq!(next.focus_entity, again.focus_entity);
}

struct TestUi<'a> {
    ctx: Context,
    panel: PrefabPanel,
    doc: &'a PrefabWorkspace,
    scene: &'a Scene,
}

impl<'a> TestUi<'a> {
    fn new(doc: &'a PrefabWorkspace, scene: &'a Scene) -> Self {
        let mut ctx = Context::new();
        build_builtin_font_atlas(&mut ctx.fonts, 1);
        cairn_rimgui::configure_theme(&mut ctx);
        ctx.io.display_size = Vec2::new(450., 740.);
        let mut ui = Self {
            ctx,
            panel: PrefabPanel::default(),
            doc,
            scene,
        };
        ui.frame(0., 0., false);
        ui
    }

    fn frame(&mut self, x: f32, y: f32, pressed: bool) -> (f32, Option<Commit>) {
        let ctx = &mut self.ctx;
        ctx.add_mouse_pos_event(x, y);
        ctx.add_mouse_button_event(MouseButton::Left, pressed);
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(Vec2::new(400., 700.), Cond::ALWAYS);
        assert!(ctx.begin_ex("Prefab", None, WindowFlags::NO_TITLE_BAR));
        let commit = self.panel.show(ctx, self.doc, self.scene);
        let last_row_y = (ctx.get_item_rect_min().y + ctx.get_item_rect_max().y) * 0.5;
        ctx.end();
        let draw = ctx.render();
        assert!(draw.valid && !draw.vertices.is_empty() && !draw.indices.is_empty());
        (last_row_y, commit)
    }

    fn click(&mut self, x: f32, y: f32) -> Option<Commit> {
        assert!(self.frame(x, y, true).1.is_none());
        self.frame(x, y, false).1
    }
}

#[test]
fn rimgui_clicking_new_stages_a_real_instance() {
    let (scene, doc, _, child) = fixture();
    let mut ui = TestUi::new(&doc, &scene);
    assert!(ui.panel.select_entity(&doc, child));
    let clicked = ui.click(355., 76.).unwrap();
    assert_eq!(clicked.workspace.instances().len(), 2);
    assert_eq!(doc.instances().len(), 1);
}

#[test]
fn rimgui_edits_are_local_until_the_draft_is_committed() {
    let (scene, doc, root, child) = fixture();
    let mut ui = TestUi::new(&doc, &scene);
    assert!(ui.panel.select_entity(&doc, child));
    ui.frame(0., 0., false);
    // Two hierarchy rows, then the name field and Visible checkbox.
    let visible_y = 223. + 2.5 * ui.ctx.get_frame_height();
    assert!(ui.click(20., visible_y).is_none());
    assert!(ui.panel.has_draft());
    assert!(!ui.panel.select_entity(&doc, root));
    assert!(ui.click(355., 76.).is_none());
    let update_y = ui.frame(0., 0., false).0;
    let next = ui
        .click(100., update_y)
        .expect("Update instance should commit");
    assert!(next.scene_changed && !next.asset_changed);
    assert_eq!(next.focus_entity, child);
    assert!(next.workspace.instances()[0].has_override(child, &Field::Visible));
    assert!(
        !next
            .scene
            .entities
            .iter()
            .find(|e| e.id == child)
            .unwrap()
            .visible
    );
    assert!(
        scene
            .entities
            .iter()
            .find(|e| e.id == child)
            .unwrap()
            .visible
    );
    assert!(!ui.panel.has_draft());
}

#[test]
fn rimgui_review_requires_confirmation_before_applying_a_field() {
    let (mut scene, mut doc, root, _) = fixture();
    let change = edit(&doc, 0, root, |node| node.visible = false);
    commit(&mut doc, &mut scene, change);
    let mut ui = TestUi::new(&doc, &scene);
    let tab_y = 8. + 54. + 5. + ui.ctx.get_frame_height() + 5. + 13.;
    // The last row pairs Apply field with Revert field, then Confirm with Cancel.
    assert!(ui.click(300., tab_y).is_none());
    let apply_y = ui.frame(0., 0., false).0;
    assert!(ui.click(80., apply_y).is_none());
    let confirm_y = ui.frame(0., 0., false).0;
    assert!(confirm_y > apply_y);
    let next = ui
        .click(80., confirm_y)
        .expect("confirmation should commit");
    assert!(next.asset_changed && !next.scene_changed);
    assert!(!next.workspace.asset().node(root).unwrap().visible);
    assert!(doc.asset().node(root).unwrap().visible);
    assert_eq!(next.workspace.instances()[0].override_count(), 0);
}

#[test]
fn spawn_checks_allocator_and_rolls_back_inconsistent_scene_data() {
    let (scene, doc, root, _) = fixture();
    for next_id in [root, u64::MAX] {
        let mut raw = serde_json::to_value(&scene).unwrap();
        raw["next_id"] = json!(next_id);
        let malformed: Scene = serde_json::from_value(raw).unwrap();
        let spawn = Action::Spawn {
            parent: None,
            offset: Vec3::ZERO,
        };
        assert!(doc.prepare(&malformed, spawn).is_err());
        assert_eq!(malformed.entities.len(), scene.entities.len());
    }
}
