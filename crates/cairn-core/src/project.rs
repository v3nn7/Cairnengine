use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::scene::Scene;

pub const PROJECT_MANIFEST_FILENAME: &str = "project.cairn";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTemplate {
    Cairn3DDemo,
    Empty3DWorld,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub name: String,
    pub version: String,
    pub engine_version: String,
    pub entry_scene: String,
    pub description: String,
}

impl ProjectManifest {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: "0.1.0".to_string(),
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            entry_scene: "scenes/main.cairn_scene.json".to_string(),
            description: "Cairn Engine 3D Project".to_string(),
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
        crate::atomic_write(&manifest_path, json.as_bytes()).with_context(|| {
            format!(
                "Failed to write project manifest: {}",
                manifest_path.display()
            )
        })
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
        fs::create_dir_all(root_dir.join("scenes"))?;
        fs::create_dir_all(root_dir.join("assets"))?;

        let manifest = Self::new(name);
        let manifest_path = root_dir.join(PROJECT_MANIFEST_FILENAME);
        manifest.save(&manifest_path)?;

        let scene_path = root_dir.join(&manifest.entry_scene);
        let mut initial_scene = Scene::default_demo();
        if template == ProjectTemplate::Empty3DWorld {
            initial_scene.entities.truncate(1);
        }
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
        let manifest_path = Self::create_project_dir_with_template(root_dir, name, template)?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
