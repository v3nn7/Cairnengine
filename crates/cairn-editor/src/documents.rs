//! Editable scene target, kept separate from the project's entry scene.
use anyhow::{Context, Result, ensure};
use cairn_scene::Scene;
use std::path::{Component, Path, PathBuf};

pub(super) fn scene_asset(name: &str) -> bool {
    let name = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    name != "project.cairn" && (name.ends_with(".cairn") || name.ends_with(".cairn_scene.json"))
}

/// Resolve an existing editable scene under this project's real root. Do not select manifests,
/// external links, or arbitrary JSON files as a save target.
pub(super) fn project_scene(root: &Path, relative: &Path) -> Result<(Scene, PathBuf)> {
    ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|p| matches!(p, Component::Normal(_) | Component::CurDir)),
        "Expected a project-relative scene path, got {}",
        relative.display()
    );
    let root = root
        .canonicalize()
        .with_context(|| format!("Cannot open project folder {}", root.display()))?;
    let path = root
        .join(relative)
        .canonicalize()
        .with_context(|| format!("Cannot find scene {}", relative.display()))?;
    ensure!(
        path.starts_with(&root) && path.is_file(),
        "Scene must be a file inside the current project"
    );
    // Custom manifest entry names are valid if they deserialize as a Scene. The browser
    // advertises opening only recognized scene assets; the manifest cannot deserialize as a Scene.
    Ok((Scene::load(&path)?, path))
}

pub(super) struct Document {
    pub active: Option<PathBuf>,
    pub issue: Option<String>,
    pub pending_open: Option<String>,
}

impl Document {
    pub fn from_open(result: Result<(Scene, PathBuf)>) -> (Self, Scene) {
        match result {
            Ok((scene, path)) => (
                Self {
                    active: Some(path),
                    issue: None,
                    pending_open: None,
                },
                scene,
            ),
            Err(err) => {
                let mut scratch = Scene::default_demo();
                scratch.name = "Scene unavailable (protected)".into();
                scratch.entities.clear();
                (
                    Self {
                        active: None,
                        issue: Some(format!("{err:#}")),
                        pending_open: None,
                    },
                    scratch,
                )
            }
        }
    }

    pub fn standalone(path: &Path) -> (Self, Scene) {
        match std::fs::metadata(path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (
                Self {
                    active: Some(path.to_owned()),
                    issue: None,
                    pending_open: None,
                },
                Scene::default_demo(),
            ),
            _ => Self::from_open(Scene::load(path).map(|s| (s, path.to_owned()))),
        }
    }

    pub fn save(&self, scene: &Scene, playing: bool) -> Result<()> {
        ensure!(!playing, "Stop Play before saving the edit scene.");
        let path = self.active.as_ref().context(
            "No writable scene: open a valid scene first. The original file has not been changed.",
        )?;
        scene.save(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "cairn-doc-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn corrupt_scene_and_manifest_remain_untouched() {
        let d = Scratch::new();
        let bad = d.0.join("damaged.cairn");
        fs::write(&bad, b"{incomplete").unwrap();
        let (doc, scene) = Document::from_open(project_scene(&d.0, Path::new("damaged.cairn")));
        assert!(doc.issue.is_some() && doc.active.is_none());
        assert!(doc.save(&scene, false).is_err());
        assert_eq!(fs::read(&bad).unwrap(), b"{incomplete");
        assert!(project_scene(&d.0, Path::new("../damaged.cairn")).is_err());
        assert!(!scene_asset("project.cairn"));
        assert!(!scene_asset("materials/wood.json"));
        assert!(scene_asset("SCENES/LEVEL.CAIRN_SCENE.JSON"));
    }
    #[test]
    fn open_edit_save_secondary_scene_and_preserve_entry() {
        let d = Scratch::new();
        let a = d.0.join("a.cairn");
        let b = d.0.join("b.cairn");
        let mut scene = Scene::default_demo();
        scene.name = "First".into();
        scene.save(&a).unwrap();
        scene.name = "Second".into();
        scene.save(&b).unwrap();
        let (doc, mut working) = Document::from_open(project_scene(&d.0, Path::new("b.cairn")));
        working.name = "Second edited".into();
        assert!(doc.save(&working, true).is_err());
        assert_eq!(Scene::load(&b).unwrap().name, "Second");
        doc.save(&working, false).unwrap();
        assert_eq!(Scene::load(&a).unwrap().name, "First");
        assert_eq!(Scene::load(&b).unwrap().name, "Second edited");
        let (reopened, scene) = Document::standalone(&b);
        assert!(reopened.issue.is_none());
        assert_eq!(scene.name, "Second edited");
    }
}
