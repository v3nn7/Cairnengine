use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "cairn_build_test_{}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&d)?;
        Ok(Self(d))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture(root: &Path) -> Result<()> {
    let m = crate::ProjectManifest::new("BuildFixture");
    m.save(root)?;
    fs::create_dir(root.join("scenes"))?;
    cairn_scene::scene::Scene::default_demo().save(&root.join(m.entry_scene))?;
    fs::write(root.join("extra.txt"), b"extra")?;
    Ok(())
}
#[test]
fn legacy_project_is_untouched_until_selected_and_saved() -> Result<()> {
    let t = Temp::new()?;
    fixture(&t.0)?;
    let mut c = BuildProfiles::load(&t.0)?;
    assert_eq!(c.profiles.len(), 8);
    assert!(!t.0.join(PROFILES_FILE).exists());
    c.selected = "linux-release".into();
    c.save(&t.0)?;
    assert_eq!(
        BuildProfiles::load(&t.0)?.selected_profile()?.mode,
        Mode::Release
    );
    fs::write(t.0.join(PROFILES_FILE), b"{broken")?;
    assert!(BuildProfiles::load(&t.0).is_err());
    assert_eq!(fs::read(t.0.join(PROFILES_FILE))?, b"{broken");
    Ok(())
}
#[test]
fn rejects_future_schemas_unknown_selections_and_unsafe_names_and_inputs() {
    let mut c = BuildProfiles {
        version: 100,
        ..Default::default()
    };
    assert!(c.validate().is_err());
    c.version = 1;
    c.selected = "missing".into();
    assert!(c.validate().is_err());
    c.selected = c.profiles[0].name.clone();
    c.profiles[2].name = c.selected.to_ascii_uppercase();
    assert!(c.validate().is_err());
    c.profiles[2].name = "../another-project".into();
    assert!(c.validate().is_err());
    c.profiles[2].name = "custom".into();
    c.profiles[2].extra_assets = vec!["../secret".into()];
    assert!(c.validate().is_err());
}
#[test]
fn builds_new_typed_artifacts_for_both_platforms_without_overwrite() -> Result<()> {
    let t = Temp::new()?;
    fixture(&t.0)?;
    let bin = t.0.join("sdk");
    fs::create_dir(&bin)?;
    let mut pe = vec![0u8; 70];
    pe[..2].copy_from_slice(b"MZ");
    pe[60..64].copy_from_slice(&64u32.to_le_bytes());
    pe[64..].copy_from_slice(b"PE\0\0\x64\x86");
    let mut elf = [0u8; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf[18] = 62;
    fs::write(bin.join("cairn-app.exe"), &pe)?;
    fs::write(bin.join("cairn-server.exe"), &pe)?;
    fs::write(bin.join("cairn-app"), elf)?;
    fs::write(bin.join("cairn-server"), elf)?;
    fs::write(bin.join("cairn_render.dll"), b"stub")?;
    fs::write(bin.join("libcairn_render.so"), b"stub")?;
    for target in [Platform::Windows, Platform::Linux] {
        let p = BuildProfile {
            name: "headless".into(),
            target,
            mode: Mode::Release,
            kind: BuildKind::DedicatedServer,
            keep_pak: false,
            extra_assets: vec![],
        };
        let b = build_with_runtime(&t.0, &p, &bin)?;
        let m: Manifest = serde_json::from_slice(&fs::read(b.directory.join(MANIFEST))?)?;
        assert_eq!(m.kind, BuildKind::DedicatedServer);
        assert!(b.directory.join(p.binary()).is_file());
        assert!(!b.directory.join(target.binary()).exists());
        assert!(!b.directory.join("cairn_render.dll").exists());
        assert!(!b.directory.join("libcairn_render.so").exists());
        assert!(fs::read_to_string(b.directory.join(m.launcher))?.contains("cairn-server"));
    }
    for target in [Platform::Windows, Platform::Linux] {
        let p = BuildProfile {
            name: "mine".into(),
            target,
            mode: Mode::Dev,
            kind: BuildKind::Desktop,
            keep_pak: target == Platform::Windows,
            extra_assets: vec!["extra.txt".into()],
        };
        let b = build_with_runtime(&t.0, &p, &bin)?;
        let out = b.directory;
        let m: Manifest = serde_json::from_slice(&fs::read(out.join(MANIFEST))?)?;
        assert_eq!(m.target, target.triple());
        assert_eq!(m.assets, b.asset_count);
        assert!(out.join(&m.launcher).is_file());
        assert_eq!(fs::read(out.join("Game/extra.txt"))?, b"extra");
        assert!(m.artifacts.iter().any(|a| a.path == target.binary()));
        assert_eq!(out.join("package/assets.pak").exists(), p.keep_pak);
        assert!(out.starts_with(t.0.canonicalize()?.join("export")));
        let again = build_with_runtime(&t.0, &p, &bin)?;
        assert_ne!(out, again.directory);
        assert!(out.join(MANIFEST).is_file());
    }
    Ok(())
}
#[test]
fn desktop_exports_carry_the_notices_and_the_selected_upscaler() -> Result<()> {
    let t = Temp::new()?;
    fixture(&t.0)?;
    let bin = t.0.join("sdk");
    fs::create_dir(&bin)?;
    let mut elf = [0u8; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf[18] = 62;
    fs::write(bin.join("cairn-app"), elf)?;
    let p = BuildProfile {
        name: "mine".into(),
        target: Platform::Linux,
        mode: Mode::Release,
        kind: BuildKind::Desktop,
        keep_pak: false,
        extra_assets: vec![],
    };
    let out = build_with_runtime(&t.0, &p, &bin)?.directory;
    let notices = fs::read_to_string(out.join("Third-party-notices.txt"))?;
    assert!(notices.contains("NNAO") && notices.contains("MIT License"));
    assert!(!out.join("third_party").exists(), "upscaling is off");

    let select = |model: &str| -> Result<()> {
        let mut file = crate::project_settings::Snapshot::load(&t.0)?;
        let mut next = file.value.clone();
        next.neural_upscaling.enabled = true;
        next.neural_upscaling.model = model.into();
        file.save(&t.0, &next)
    };
    select("")?;
    let models = build_with_runtime(&t.0, &p, &bin)?
        .directory
        .join("third_party/cunny");
    assert!(models.join("CuNNy-fast-SOFT.glsl").is_file());
    assert!(models.join("LICENSE").is_file() && models.join("COPYING.GPL3").is_file());

    fs::create_dir(t.0.join("upscalers"))?;
    fs::write(t.0.join("upscalers/own.glsl"), b"mine")?;
    select("own.glsl")?;
    let models = build_with_runtime(&t.0, &p, &bin)?
        .directory
        .join("third_party/cunny");
    assert_eq!(fs::read(models.join("own.glsl"))?, b"mine");
    for missing in ["nowhere.glsl", "../outside.glsl"] {
        select(missing)?;
        assert!(build_with_runtime(&t.0, &p, &bin).is_err());
    }
    Ok(())
}
#[test]
fn dedicated_export_rejects_enabled_csharp_before_reading_missing_dll() -> Result<()> {
    use cairn_scene::{Scene, scene::ScriptComponent};
    let t = Temp::new()?;
    fixture(&t.0)?;
    let bin = t.0.join("sdk");
    fs::create_dir(&bin)?;
    let mut elf = [0u8; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf[18] = 62;
    fs::write(bin.join("cairn-server"), elf)?;
    let p = BuildProfile {
        name: "server".into(),
        target: Platform::Linux,
        mode: Mode::Release,
        kind: BuildKind::DedicatedServer,
        keep_pak: false,
        extra_assets: vec![],
    };
    let meta = crate::ProjectManifest::load(&t.0)?;
    let entry = t.0.join(meta.entry_scene);
    let mut scene = Scene::load(&entry)?;
    validate_dedicated_scene(&scene)?;
    for (name, enabled) in [("NativeController", true), ("cs:MoveProbe", false)] {
        scene.entities[0].script = Some(ScriptComponent {
            name: name.into(),
            enabled,
        });
        scene.save(&entry)?;
        assert!(
            build_with_runtime(&t.0, &p, &bin)?
                .directory
                .join(MANIFEST)
                .is_file()
        );
    }
    scene.entities[0].script.as_mut().unwrap().enabled = true;
    scene.save(&entry)?;
    let err = build_with_runtime(&t.0, &p, &bin)
        .err()
        .expect("C# must be rejected");
    assert!(
        err.to_string()
            .contains("C# gameplay is not implemented for the dedicated server")
    );
    assert_eq!(
        fs::read_dir(t.0.join("export"))?.count(),
        2,
        "rejection must not reserve a partial export"
    );
    Ok(())
}

#[test]
fn wrong_runtime_and_broken_dependencies_cannot_publish_manifest() -> Result<()> {
    let t = Temp::new()?;
    fixture(&t.0)?;
    let p = BuildProfiles::default().profiles.remove(0);
    fs::write(t.0.join("cairn-app.exe"), [0u8; 64])?;
    assert!(build_with_runtime(&t.0, &p, &t.0).is_err());
    assert!(!t.0.join("export").exists());
    Ok(())
}
#[test]
#[ignore = "explicit native acceptance; requires installed matching release player"]
fn staged_native_player_reads_packaged_project_headlessly() -> Result<()> {
    let t = Temp::new()?;
    fixture(&t.0)?;
    let c = BuildProfiles {
        selected: if cfg!(target_os = "windows") {
            "windows-release"
        } else {
            "linux-release"
        }
        .into(),
        ..Default::default()
    };
    let b = build_selected(&t.0, &c)?;
    let exe = b.directory.join(c.selected_profile()?.target.binary());
    let child = std::process::Command::new(exe)
        .current_dir(b.directory.join("Game"))
        .args(["--project", ".", "--simulate", "1"])
        .output()?;
    ensure!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let log = String::from_utf8_lossy(&child.stderr);
    ensure!(
        log.contains("BuildFixture"),
        "unexpected project load: {log}"
    );
    let _: serde_json::Value =
        serde_json::from_slice(&child.stdout).context("headless simulation report")?;
    Ok(())
}

// Uses the real compiler output from scripts/verify-managed.ps1.
#[test]
#[ignore = "requires compiled native Release player and managed fixture SDK"]
fn exported_managed_player_runs_actual_csharp_and_requires_trust() -> Result<()> {
    let t = Temp::new()?;
    fixture(&t.0)?;
    let dir = PathBuf::from(
        std::env::var_os("CAIRN_MANAGED_TEST").context("CAIRN_MANAGED_TEST fixture directory")?,
    );
    let meta = crate::ProjectManifest::load(&t.0)?;
    let mut scene = cairn_scene::scene::Scene::load(&t.0.join(&meta.entry_scene))?;
    let id = scene.add_empty("Managed marker", None);
    let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
    e.script = Some(cairn_scene::scene::ScriptComponent {
        name: "cs:MoveCube".into(),
        enabled: true,
    });
    scene.save(&t.0.join(&meta.entry_scene))?;
    fs::create_dir_all(t.0.join("scripts/out"))?;
    fs::copy(
        dir.join("v1/MoveCube.cs.dll"),
        t.0.join("scripts/out/MoveCube.cs.dll"),
    )?;
    let cfg = BuildProfiles {
        selected: if cfg!(target_os = "windows") {
            "windows-release"
        } else {
            "linux-release"
        }
        .into(),
        ..Default::default()
    };
    let b = build_selected(&t.0, &cfg)?;
    let manifest: Manifest = serde_json::from_slice(&fs::read(b.directory.join(MANIFEST))?)?;
    assert!(manifest.managed_scripts);
    assert!(b.directory.join("managed/Cairn.Managed.Host.dll").is_file());
    assert!(
        b.directory
            .join("Game/scripts/out/MoveCube.cs.dll")
            .is_file()
    );
    let exe = b.directory.join(cfg.selected_profile()?.binary());
    let untrusted = std::process::Command::new(&exe)
        .current_dir(b.directory.join("Game"))
        .args(["--project", ".", "--simulate", "3"])
        .output()?;
    ensure!(
        untrusted.status.success(),
        "{}",
        String::from_utf8_lossy(&untrusted.stderr)
    );
    let untrusted: serde_json::Value = serde_json::from_slice(&untrusted.stdout)?;
    assert!(untrusted.get("managed_scripts").is_none());
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd.exe");
        c.args(["/D", "/C", "Play.cmd", "--simulate", "3"]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = std::process::Command::new("sh");
        c.args(["./play.sh", "--simulate", "3"]);
        c
    };
    cmd.current_dir(&b.directory)
        .env_remove("CAIRN_MANAGED_HOST");
    #[cfg(windows)]
    {
        let w = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?);
        cmd.env("PATH", std::env::join_paths([w.join("System32"), w])?);
    }
    let child = cmd.output()?;
    ensure!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&child.stdout)?;
    let script = &json["managed_scripts"][0];
    assert_eq!(script["type"], "MoveCube");
    assert_eq!(script["generation"], 1);
    assert_eq!(script["entities"][0]["id"], id);
    let position = &script["entities"][0]["position"];
    assert!((position[0].as_f64().unwrap() - 0.05).abs() < 0.001);
    assert_eq!(position[1], 6.0);
    Ok(())
}
