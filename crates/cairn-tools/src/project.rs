use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use cairn_scene::scene::Scene;

pub const PROJECT_MANIFEST_FILENAME: &str = "project.cairn";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTemplate {
    Cairn3DDemo,
    Empty3DWorld,
    /// Main camera with health, a damage volume, a checkpoint, and a cube spawner.
    Playground,
}

/// Source authoring preference only. Existing bindings still determine the runtime.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptLanguage {
    #[default]
    Rust,
    #[serde(rename = "csharp")]
    CSharp,
}
impl ScriptLanguage {
    pub const NEW_PROJECT: Self = Self::CSharp;
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::CSharp => "C#",
        }
    }
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Rust => "rs",
            Self::CSharp => "cs",
        }
    }
    pub const fn other(self) -> Self {
        match self {
            Self::Rust => Self::CSharp,
            Self::CSharp => Self::Rust,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub name: String,
    pub version: String,
    pub engine_version: String,
    pub entry_scene: String,
    pub description: String,
    #[serde(default)]
    pub script_language: ScriptLanguage,
}

impl ProjectManifest {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: "0.1.0".to_string(),
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            entry_scene: "scenes/main.cairn_scene.json".to_string(),
            description: "Cairn Engine 3D Project".to_string(),
            script_language: ScriptLanguage::NEW_PROJECT,
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let manifest_path = if path.is_dir() {
            path.join(PROJECT_MANIFEST_FILENAME)
        } else {
            path.to_path_buf()
        };
        let raw = fs::read_to_string(&manifest_path).with_context(|| {
            format!(
                "Failed to read project manifest: {}",
                manifest_path.display()
            )
        })?;
        let manifest: Self = serde_json::from_str(&raw).with_context(|| {
            format!(
                "Failed to parse project manifest: {}",
                manifest_path.display()
            )
        })?;
        Ok(manifest)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let manifest_path = if path.is_dir() {
            path.join(PROJECT_MANIFEST_FILENAME)
        } else {
            path.to_path_buf()
        };
        let json = serde_json::to_string_pretty(self)?;
        cairn_base::atomic_write(&manifest_path, json.as_bytes()).with_context(|| {
            format!(
                "Failed to write project manifest: {}",
                manifest_path.display()
            )
        })
    }

    /// Persist only the preference, preserving unrelated fields and all script assets.
    pub fn set_script_language(root_dir: &Path, language: ScriptLanguage) -> Result<()> {
        let path = root_dir.join(PROJECT_MANIFEST_FILENAME);
        let raw = fs::read(&path)?;
        let _: Self = serde_json::from_slice(&raw).context("invalid project manifest")?;
        let mut document: serde_json::Value = serde_json::from_slice(&raw)?;
        document["script_language"] = serde_json::to_value(language)?;
        cairn_base::atomic_write(&path, &serde_json::to_vec_pretty(&document)?)?;
        Ok(())
    }

    /// Scaffolds a new Cairn project directory on disk and returns the manifest path.
    pub fn create_project_dir(root_dir: &Path, name: &str) -> Result<PathBuf> {
        Self::create_project_dir_with_template(root_dir, name, ProjectTemplate::Cairn3DDemo)
    }

    /// Scaffolds a new Cairn project directory using the selected [`ProjectTemplate`].
    pub fn create_project_dir_with_template(
        root_dir: &Path,
        name: &str,
        template: ProjectTemplate,
    ) -> Result<PathBuf> {
        Self::create_project_dir_with_language(
            root_dir,
            name,
            template,
            ScriptLanguage::NEW_PROJECT,
        )
    }

    pub fn create_project_dir_with_language(
        root_dir: &Path,
        name: &str,
        template: ProjectTemplate,
        language: ScriptLanguage,
    ) -> Result<PathBuf> {
        fs::create_dir_all(root_dir.join("scenes"))?;
        fs::create_dir_all(root_dir.join("assets"))?;
        fs::create_dir_all(root_dir.join("scripts"))?;

        let mut manifest = Self::new(name);
        manifest.script_language = language;
        if template == ProjectTemplate::Playground {
            manifest.description =
                "Playground with health, a damage trigger, a checkpoint, and a cube spawner"
                    .to_string();
        }
        let manifest_path = root_dir.join(PROJECT_MANIFEST_FILENAME);
        manifest.save(&manifest_path)?;

        let scene_path = root_dir.join(&manifest.entry_scene);
        let initial_scene = match template {
            ProjectTemplate::Cairn3DDemo => Scene::default_demo(),
            ProjectTemplate::Empty3DWorld => {
                let mut scene = Scene::default_demo();
                scene.entities.truncate(1);
                scene
            }
            ProjectTemplate::Playground => playground_scene(),
        };
        initial_scene.save(&scene_path)?;

        init_project_git_repo(root_dir, None);

        Ok(manifest_path)
    }

    /// Scaffolds a new Cairn project directory, initializes `.git` + `.gitignore`,
    /// and optionally configures an `origin` remote repository URL.
    pub fn create_project_dir_with_git(
        root_dir: &Path,
        name: &str,
        template: ProjectTemplate,
        remote_url: Option<&str>,
    ) -> Result<PathBuf> {
        Self::create_project_dir_with_git_and_language(
            root_dir,
            name,
            template,
            remote_url,
            ScriptLanguage::NEW_PROJECT,
        )
    }

    pub fn create_project_dir_with_git_and_language(
        root_dir: &Path,
        name: &str,
        template: ProjectTemplate,
        remote_url: Option<&str>,
        language: ScriptLanguage,
    ) -> Result<PathBuf> {
        let manifest_path =
            Self::create_project_dir_with_language(root_dir, name, template, language)?;
        if let Some(url) = remote_url.map(str::trim).filter(|u| !u.is_empty()) {
            set_project_git_remote(root_dir, url);
        }
        Ok(manifest_path)
    }
}

/// Initializes a `.git` repository and writes a default `.gitignore` for a Cairn project.
/// Fails silently if `git` is unavailable so offline scaffolding still succeeds.
pub fn init_project_git_repo(root_dir: &Path, remote_url: Option<&str>) {
    let gitignore_path = root_dir.join(".gitignore");
    if !gitignore_path.exists() {
        let content = "# Cairn Engine generated artifacts\n\
target/\n\
export/\n\
scripts/out/\n\
*.dll\n\
*.so\n\
*.dylib\n\
*.pdb\n\
*.tmp\n";
        let _ = fs::write(&gitignore_path, content);
    }

    if !root_dir.join(".git").exists() {
        let mut cmd = std::process::Command::new("git");
        cmd.arg("init").current_dir(root_dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let _ = cmd.output();
    }

    if let Some(url) = remote_url.map(str::trim).filter(|u| !u.is_empty()) {
        set_project_git_remote(root_dir, url);
    }
}

/// Adds or updates the `origin` Git remote for a Cairn project directory.
pub fn set_project_git_remote(root_dir: &Path, remote_url: &str) {
    let url = remote_url.trim();
    if url.is_empty() {
        return;
    }
    let mut cmd = std::process::Command::new("git");
    cmd.args(["remote", "add", "origin", url])
        .current_dir(root_dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let res = cmd.output();
    if res.is_ok_and(|o| !o.status.success()) {
        let mut set_cmd = std::process::Command::new("git");
        set_cmd
            .args(["remote", "set-url", "origin", url])
            .current_dir(root_dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            set_cmd.creation_flags(0x0800_0000);
        }
        let _ = set_cmd.output();
    }
}

/// Named cube the playground spawner clones. Must match the entity `name`.
const PLAYGROUND_CUBE_PREFAB: &str = "CubePrefab";

/// Scene with a 100 HP main camera, a damage volume ahead of it, a reachable
/// checkpoint, and a spawner that clones [`PLAYGROUND_CUBE_PREFAB`].
fn playground_scene() -> Scene {
    use cairn_components::comp_checkpoint::{CheckpointComponent, SpawnTransform};
    use cairn_components::comp_health::HealthComponent;
    use cairn_components::comp_trigger::{TriggerShape, TriggerVolumeComponent};
    use cairn_scene::play_session::spawner_for_prefab;
    use cairn_scene::scene::CameraComponent;
    use glam::Vec3;

    let mut scene = Scene::default_demo();
    scene.name = "Playground".to_string();
    for id in [2_u64, 3, 4, 5, 6] {
        scene.delete_entity_recursive(id);
    }

    let camera_id = scene.add_empty("Main Camera", None);
    if let Some(cam) = scene.entities.iter_mut().find(|e| e.id == camera_id) {
        cam.position = Vec3::new(0.0, 1.7, 0.0);
        cam.rotation_deg = Vec3::ZERO;
        cam.camera_component = Some(CameraComponent::default());
        cam.health = Some(HealthComponent::new(100.0));
    }

    // Forward at yaw 0 is +X. Keep the volume clear of the spawn point.
    let hazard_id = scene.add_empty("Damage Trigger", None);
    if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == hazard_id) {
        ent.position = Vec3::new(4.0, 1.0, 0.0);
        let mut trigger = TriggerVolumeComponent::new(TriggerShape::Box {
            half_extents: Vec3::new(1.25, 1.25, 1.25),
        });
        trigger.damage_per_second = 20.0;
        ent.trigger = Some(trigger);
    }

    let checkpoint_pos = Vec3::new(10.0, 0.4, 0.0);
    let checkpoint_id = scene.add_cube("Checkpoint", checkpoint_pos);
    if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == checkpoint_id) {
        ent.scale = Vec3::splat(0.45);
        ent.color = [0.25, 0.78, 0.45];
        ent.checkpoint = Some(
            CheckpointComponent::new(
                checkpoint_id,
                1,
                SpawnTransform::from_position(checkpoint_pos),
            )
            .with_name("Checkpoint")
            .with_radius(2.5),
        );
    }

    let prefab_id = scene.add_cube(PLAYGROUND_CUBE_PREFAB, Vec3::new(-3.0, 0.5, 4.0));
    if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == prefab_id) {
        ent.scale = Vec3::splat(0.6);
        ent.color = [0.95, 0.72, 0.22];
    }

    let spawner_pos = Vec3::new(-2.0, 0.0, -5.0);
    let spawner_id = scene.add_empty("Cube Spawner", None);
    if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == spawner_id) {
        ent.position = spawner_pos;
        ent.spawner = Some(spawner_for_prefab(PLAYGROUND_CUBE_PREFAB, 3, spawner_pos));
    }

    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_projects_default_to_csharp_but_missing_legacy_field_is_rust() {
        let new = ProjectManifest::new("New");
        assert_eq!(new.script_language, ScriptLanguage::CSharp);
        let mut old = serde_json::to_value(new).unwrap();
        old.as_object_mut().unwrap().remove("script_language");
        let legacy: ProjectManifest = serde_json::from_value(old).unwrap();
        assert_eq!(legacy.script_language, ScriptLanguage::Rust);
    }

    #[test]
    fn roundtrip_project_manifest() {
        let temp_dir = std::env::temp_dir().join("cairn_core_test_project");
        let _ = fs::remove_dir_all(&temp_dir);

        let manifest_path = ProjectManifest::create_project_dir(&temp_dir, "TestWorld").unwrap();
        let loaded = ProjectManifest::load(&manifest_path).unwrap();
        assert_eq!(loaded.name, "TestWorld");
        assert!(temp_dir.join(&loaded.entry_scene).exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn empty_3d_world_template_keeps_only_ground_plane() {
        let temp_dir = std::env::temp_dir().join("cairn_core_test_empty_template");
        let _ = fs::remove_dir_all(&temp_dir);

        let manifest_path = ProjectManifest::create_project_dir_with_template(
            &temp_dir,
            "BlankWorld",
            ProjectTemplate::Empty3DWorld,
        )
        .unwrap();
        let loaded = ProjectManifest::load(&manifest_path).unwrap();
        let scene = Scene::load(&temp_dir.join(&loaded.entry_scene)).unwrap();
        assert_eq!(scene.entities.len(), 1);
        assert_eq!(scene.entities[0].name, "Ground Plane");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn playground_template_scaffolds_health_trigger_checkpoint_and_spawner() {
        use cairn_scene::play_session::{PlayEvent, PlayInput, PlaySession};
        use cairn_scene::scene::MeshKind;

        let temp_dir = std::env::temp_dir().join("cairn_core_test_playground_template");
        let _ = fs::remove_dir_all(&temp_dir);

        let manifest_path = ProjectManifest::create_project_dir_with_template(
            &temp_dir,
            "Playground",
            ProjectTemplate::Playground,
        )
        .unwrap();
        let loaded = ProjectManifest::load(&manifest_path).unwrap();
        let scene = Scene::load(&temp_dir.join(&loaded.entry_scene)).unwrap();

        let camera = scene
            .entities
            .iter()
            .find(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main))
            .expect("main camera");
        let health = camera.health.as_ref().expect("camera health");
        assert!((health.hp - 100.0).abs() < 1e-3);
        assert!((health.max_hp - 100.0).abs() < 1e-3);

        let hazard = scene
            .entities
            .iter()
            .find(|e| e.trigger.is_some())
            .expect("damage trigger");
        let trigger = hazard.trigger.as_ref().unwrap();
        assert!(trigger.damage_per_second > 0.0);
        assert!(
            hazard.position.x > camera.position.x + 1.0,
            "damage volume should sit in front of the player (+X)"
        );
        assert!(hazard.position.z.abs() < 1.0);

        let checkpoint = scene
            .entities
            .iter()
            .find(|e| e.checkpoint.is_some())
            .expect("checkpoint");
        assert!(checkpoint.checkpoint.as_ref().unwrap().activation_radius > 0.0);
        assert!(checkpoint.position.distance(camera.position) < 16.0);

        let spawner_ent = scene
            .entities
            .iter()
            .find(|e| e.spawner.is_some())
            .expect("spawner");
        let prefab_id = spawner_ent
            .spawner
            .as_ref()
            .unwrap()
            .waves
            .first()
            .and_then(|wave| wave.entries.first())
            .map(|entry| entry.prefab_id.as_str())
            .unwrap();
        assert_eq!(prefab_id, PLAYGROUND_CUBE_PREFAB);
        assert!(scene.entities.iter().any(|e| {
            e.name == prefab_id && e.mesh == MeshKind::Cube && e.id != spawner_ent.id
        }));

        let mut scene = scene;
        let mut session = PlaySession::begin(&scene);
        let spawned = session.step(
            &mut scene,
            PlayInput {
                dt: 0.25,
                ..PlayInput::default()
            },
        );
        assert!(
            spawned
                .iter()
                .any(|e| matches!(e, PlayEvent::Spawned { count } if *count > 0))
        );
        assert!(
            scene
                .entities
                .iter()
                .any(|e| e.name.starts_with(&format!("{PLAYGROUND_CUBE_PREFAB} #")))
        );

        let walk = PlayInput {
            forward: true,
            dt: 0.5,
            ..PlayInput::default()
        };
        let mut saw_checkpoint = false;
        let mut min_hp = 100.0_f32;
        for _ in 0..10 {
            let events = session.step(&mut scene, walk);
            if events
                .iter()
                .any(|e| matches!(e, PlayEvent::Checkpoint { .. }))
            {
                saw_checkpoint = true;
            }
            if let Some((hp, _)) = session.player_hp(&scene) {
                min_hp = min_hp.min(hp);
            }
        }
        assert!(
            min_hp < 100.0,
            "player should take damage from the volume, hp={min_hp}"
        );
        assert!(
            saw_checkpoint,
            "player should be able to reach the checkpoint"
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
