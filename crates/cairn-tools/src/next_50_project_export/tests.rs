use super::*;
use crate::asset_db::AssetGuid;
use crate::project::ProjectManifest;
use cairn_scene::scene::AudioSourceComponent;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self> {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cairn_export_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Only directories successfully created by Scratch::new are owned here.
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MAIN: &str = "scenes/main.cairn_scene.json";
const MESH: &str = "assets/meshes/robot.gltf";
const BIN: &str = "assets/buffers/robot data.bin";

fn fixture(root: &Path) -> Result<()> {
    for subdir in [
        "scenes",
        "assets/meshes",
        "assets/buffers",
        "audio",
        "scripts",
    ] {
        fs::create_dir_all(root.join(subdir))?;
    }
    let mut project = ProjectManifest::new("Walker");
    project.entry_scene = r".\scenes\main.cairn_scene.json".into();
    let mut metadata = serde_json::to_value(project)?;
    metadata["custom"] = "preserve".into();
    fs::write(root.join(PROJECT), serde_json::to_vec(&metadata)?)?;
    let mut scene = Scene::default_demo();
    scene.entities[0].mesh_path = Some(r"assets\meshes\robot.gltf".into());
    scene.entities[0].audio_source = Some(AudioSourceComponent {
        clip: "audio/step.wav".into(),
        ..Default::default()
    });
    let mut doc = serde_json::to_value(scene)?;
    doc["entities"][0]["custom"] = 42.into();
    fs::write(root.join(MAIN), serde_json::to_vec(&doc)?)?;
    fs::write(root.join(MESH), br#"{"buffers":[{"uri":"../buffers/robot%20data.bin","byteLength":3}],"images":[{"uri":"../skin.png"},{"uri":"data:image/png;base64,AA=="}]}"#)?;
    fs::write(root.join(BIN), [0, 1, 255])?;
    fs::write(root.join("assets/skin.png"), [137, 80, 78, 71])?;
    fs::write(root.join("audio/step.wav"), b"RIFF")?;
    fs::write(root.join("scripts/logic.rs"), b"fn tick() {}")?;
    fs::write(root.join("settings.json"), b"{}")?;
    fs::write(root.join("assets/unused.txt"), b"unreferenced")?;
    Ok(())
}

#[test]
fn reproducible_graph_and_runtime_round_trip() -> Result<()> {
    let temp = Scratch::new()?;
    let a = temp.0.join("A");
    let b = temp.0.join("B");
    fixture(&a)?;
    fixture(&b)?;
    let original = fs::read(a.join(MAIN))?;
    let mut db = AssetDatabase::new();
    let [skin, settings] = [AssetGuid::new(1), AssetGuid::new(2)];
    db.register(skin, "assets/skin.png")?;
    db.register(settings, "settings.json")?;
    db.add_dependency(skin, settings)?;
    db.add_dependency(settings, skin)?;
    let first = temp.0.join("one");
    let second = temp.0.join("two");
    let package = export_project(
        &a,
        &first,
        ExportOptions {
            extra_roots: &[r"scripts\logic.rs", MESH, MESH],
            database: Some(&db),
        },
    )?;
    export_project(
        &b.join(PROJECT),
        &second,
        ExportOptions {
            extra_roots: &[MESH, "./scripts/logic.rs"],
            database: Some(&db),
        },
    )?;
    for file in [PAK_FILENAME, MANIFEST_FILENAME] {
        assert_eq!(fs::read(first.join(file))?, fs::read(second.join(file))?);
    }
    let opened = ProjectPackage::open(&first)?;
    assert_eq!(package.manifest(), opened.manifest());
    assert_eq!(opened.manifest().entry_scene, MAIN);
    assert_eq!(opened.manifest().archive_sha256.len(), 64);
    assert_eq!(
        opened.archive().toc().find(MESH).unwrap().dependencies,
        [BIN, "assets/skin.png"]
    );
    assert_eq!(
        opened.archive().toc().find(MAIN).unwrap().dependencies,
        [MESH, "audio/step.wav"]
    );
    assert_eq!(
        opened
            .archive()
            .toc()
            .find("assets/skin.png")
            .unwrap()
            .dependencies,
        ["settings.json"]
    );
    assert_eq!(opened.archive().read_entry_verified(BIN)?, [0, 1, 255]);
    assert!(!opened.archive().contains("assets/unused.txt"));
    assert_eq!(
        opened
            .archive()
            .toc()
            .find("scripts/logic.rs")
            .unwrap()
            .kind,
        AssetKind::Script
    );
    assert_eq!(
        opened.entry_scene()?.entities[0].mesh_path.as_deref(),
        Some(MESH)
    );

    let player = temp.0.join("runtime");
    let descriptor = opened.materialize_new(&player)?;
    let project = ProjectManifest::load(&descriptor)?;
    Scene::load(&player.join(project.entry_scene))?;
    let meta: serde_json::Value = serde_json::from_slice(&fs::read(descriptor)?)?;
    let doc: serde_json::Value = serde_json::from_slice(&fs::read(player.join(MAIN))?)?;
    assert_eq!(meta["custom"], "preserve");
    assert_eq!(doc["entities"][0]["custom"], 42);
    assert_eq!(fs::read(a.join(MAIN))?, original);
    assert!(opened.materialize_new(&player).is_err());
    assert!(export_project(&a, &first, ExportOptions::default()).is_err());
    assert_eq!(ProjectPackage::open(&first)?.manifest(), package.manifest());
    Ok(())
}

#[test]
fn missing_or_escaping_assets_never_create_output() -> Result<()> {
    let temp = Scratch::new()?;
    let root = temp.0.join("source");
    let out = temp.0.join("dest");
    fixture(&root)?;
    for uri in [
        "missing.bin",
        "%2e%2e/../../outside",
        "https://host/m",
        "/absolute",
        "bad%ZZ",
    ] {
        let doc = serde_json::json!({"buffers": [{"uri": uri}]});
        fs::write(root.join(MESH), serde_json::to_vec(&doc)?)?;
        let err = export_project(&root, &out, ExportOptions::default()).unwrap_err();
        assert!(format!("{err:#}").contains(MESH), "{err:#}");
        assert!(!out.exists());
    }
    Ok(())
}

#[test]
fn missing_guid_stops_only_reachable_assets() -> Result<()> {
    let temp = Scratch::new()?;
    fixture(&temp.0)?;
    let mut db = AssetDatabase::new();
    db.register(AssetGuid::new(1), "scripts/logic.rs")?;
    db.add_dependency(AssetGuid::new(1), AssetGuid::new(9))?;
    build_pak(
        &temp.0,
        ExportOptions {
            database: Some(&db),
            ..Default::default()
        },
    )?;
    let error = build_pak(
        &temp.0,
        ExportOptions {
            database: Some(&db),
            extra_roots: &["scripts/logic.rs"],
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("scripts/logic.rs"));
    Ok(())
}

#[test]
fn nonportable_paths_and_collisions_are_rejected() {
    for path in [
        "/file",
        r"\\server\file",
        "C:/file",
        "safe/C:alt",
        "../file",
        "a/../../b",
        "f\0ile",
        "NUL.txt",
        "x/Lpt9",
        "x./y",
        "a/ /x",
    ] {
        assert!(source::relative(path).is_err(), "{path}");
    }
    assert!(check_names(["Prop.png", "prop.png"].into_iter()).is_err());
    assert!(check_names(["file", "FILE/child"].into_iter()).is_err());
}

#[test]
fn mismatched_manifest_and_corrupt_payload_are_rejected() -> Result<()> {
    let temp = Scratch::new()?;
    fixture(&temp.0)?;
    let dir = temp.0.join("package");
    let package = export_project(&temp.0, &dir, ExportOptions::default())?;
    let mut manifest = package.manifest().clone();
    manifest.assets[0].dependencies.push("fake".into());
    fs::write(dir.join(MANIFEST_FILENAME), serde_json::to_vec(&manifest)?)?;
    assert!(ProjectPackage::open(&dir).is_err());
    let mut bytes = fs::read(dir.join(PAK_FILENAME))?;
    bytes[package.archive().toc().find(BIN).unwrap().offset as usize] ^= 1;
    assert!(ProjectPackage::from_pak(bytes).is_err());
    Ok(())
}

#[test]
fn valid_pak_checksums_do_not_hide_missing_scene_dependencies() -> Result<()> {
    let mut pak = PakBuilder::new();
    pak.add_asset(
        PROJECT,
        AssetKind::Config,
        serde_json::to_vec(&ProjectManifest::new("Walker"))?,
        vec![MAIN.into()],
    )?;
    let mut scene = Scene::default_demo();
    scene.entities[0].mesh_path = Some(MESH.into());
    pak.add_asset(MAIN, AssetKind::Scene, serde_json::to_vec(&scene)?, vec![])?;
    let err = ProjectPackage::from_pak(pak.build_bytes()?).unwrap_err();
    assert!(err.to_string().contains(MESH));
    Ok(())
}

#[test]
fn unreferenced_content_is_ignored_but_referenced_content_changes_the_digest() -> Result<()> {
    let temp = Scratch::new()?;
    fixture(&temp.0)?;
    let snapshot = || -> Result<String> {
        let pak = build_pak(&temp.0, ExportOptions::default())?;
        Ok(ProjectPackage::from_pak(pak)?
            .manifest()
            .archive_sha256
            .clone())
    };
    let original = snapshot()?;
    fs::write(temp.0.join("assets/unused.txt"), b"changed")?;
    assert_eq!(snapshot()?, original);
    fs::write(temp.0.join(BIN), [0, 1, 254])?;
    assert_ne!(snapshot()?, original);
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlink_outside_project_is_rejected() -> Result<()> {
    let temp = Scratch::new()?;
    let root = temp.0.join("source");
    fixture(&root)?;
    let outside = temp.0.join("outside");
    fs::write(&outside, b"outside")?;
    std::os::unix::fs::symlink(outside, root.join("link"))?;
    assert!(
        build_pak(
            &root,
            ExportOptions {
                extra_roots: &["link"],
                ..Default::default()
            }
        )
        .is_err()
    );
    Ok(())
}
