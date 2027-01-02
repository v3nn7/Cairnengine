//! Per-project desktop builds. Project JSON specifies data, never build commands or runtime sources.
use super::{ExportOptions, ProjectPackage, build_pak, export_project, source};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const PROFILES_FILE: &str = "build-profiles.json";
const MANIFEST: &str = "build-manifest.json";
const BIN_STEM: &str = "cairn-app";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Linux,
}
impl Platform {
    pub fn triple(self) -> &'static str {
        match self {
            Self::Windows => "x86_64-pc-windows-msvc",
            Self::Linux => "x86_64-unknown-linux-gnu",
        }
    }
    fn binary(self) -> &'static str {
        match self {
            Self::Windows => "cairn-app.exe",
            Self::Linux => BIN_STEM,
        }
    }
    fn host(self) -> bool {
        cfg!(target_arch = "x86_64")
            && match self {
                Self::Windows => cfg!(all(target_os = "windows", target_env = "msvc")),
                Self::Linux => cfg!(all(target_os = "linux", target_env = "gnu")),
            }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Dev,
    Release,
}
impl Mode {
    fn directory(self) -> &'static str {
        match self {
            Self::Dev => "debug",
            Self::Release => "release",
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildKind {
    #[default]
    Desktop,
    DedicatedServer,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildProfile {
    pub name: String,
    pub target: Platform,
    pub mode: Mode,
    #[serde(default)]
    pub kind: BuildKind,
    #[serde(default)]
    pub keep_pak: bool,
    #[serde(default)]
    pub extra_assets: Vec<String>,
}
impl BuildProfile {
    fn binary(&self) -> &'static str {
        match (self.kind, self.target) {
            (BuildKind::Desktop, p) => p.binary(),
            (BuildKind::DedicatedServer, Platform::Windows) => "cairn-server.exe",
            (BuildKind::DedicatedServer, Platform::Linux) => "cairn-server",
        }
    }
    fn cargo_bin(&self) -> &'static str {
        match self.kind {
            BuildKind::Desktop => BIN_STEM,
            BuildKind::DedicatedServer => "cairn-server",
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildProfiles {
    pub version: u32,
    pub selected: String,
    pub profiles: Vec<BuildProfile>,
}
impl Default for BuildProfiles {
    fn default() -> Self {
        let mut profiles = Vec::new();
        for (os, target) in [("windows", Platform::Windows), ("linux", Platform::Linux)] {
            for (flavor, mode) in [("dev", Mode::Dev), ("release", Mode::Release)] {
                profiles.push(BuildProfile {
                    name: format!("{os}-{flavor}"),
                    target,
                    mode,
                    kind: BuildKind::Desktop,
                    keep_pak: false,
                    extra_assets: vec![],
                });
                profiles.push(BuildProfile {
                    name: format!("{os}-server-{flavor}"),
                    target,
                    mode,
                    kind: BuildKind::DedicatedServer,
                    keep_pak: false,
                    extra_assets: vec![],
                });
            }
        }
        Self {
            version: 1,
            selected: format!(
                "{}-{}",
                if cfg!(target_os = "linux") {
                    "linux"
                } else {
                    "windows"
                },
                if cfg!(debug_assertions) {
                    "dev"
                } else {
                    "release"
                }
            ),
            profiles,
        }
    }
}
impl BuildProfiles {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1,
            "unsupported build profile schema {}",
            self.version
        );
        ensure!(
            (1..=64).contains(&self.profiles.len()),
            "expected 1..64 build profiles"
        );
        let mut names = BTreeSet::new();
        for p in &self.profiles {
            ensure!(
                !p.name.is_empty()
                    && p.name.len() <= 64
                    && p.name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
                "invalid build profile name {:?}",
                p.name
            );
            ensure!(
                names.insert(p.name.to_ascii_lowercase()),
                "duplicate build profile {:?}",
                p.name
            );
            ensure!(p.extra_assets.len() <= 256, "too many extra assets");
            for a in &p.extra_assets {
                ensure!(
                    source::relative(a)? == *a
                        && !a.starts_with("export/")
                        && !a.starts_with(".git/")
                        && a != PROFILES_FILE,
                    "invalid extra asset {a:?}"
                );
            }
        }
        self.selected_profile()?;
        Ok(())
    }
    pub fn selected_profile(&self) -> Result<&BuildProfile> {
        self.profiles
            .iter()
            .find(|p| p.name == self.selected)
            .with_context(|| format!("unknown selected profile {:?}", self.selected))
    }
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(PROFILES_FILE);
        let mut cfg: Self = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
            Ok(m) => {
                ensure!(
                    m.is_file() && m.len() <= 512 * 1024,
                    "invalid {PROFILES_FILE}"
                );
                serde_json::from_slice(&fs::read(path)?).context(PROFILES_FILE)?
            }
        };
        cfg.validate()?;
        // v1 documents written before dedicated server support remain valid.
        // Add missing server presets in memory; no implicit save or selection change.
        for preset in Self::default()
            .profiles
            .into_iter()
            .filter(|p| p.kind == BuildKind::DedicatedServer)
        {
            if cfg.profiles.len() < 64
                && !cfg
                    .profiles
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&preset.name))
            {
                cfg.profiles.push(preset);
            }
        }
        Ok(cfg)
    }
    /// Explicit save only. Reading a legacy project never creates files.
    pub fn save(&self, root: &Path) -> Result<()> {
        self.validate()?;
        ensure!(
            root.join(crate::PROJECT_MANIFEST_FILENAME).is_file(),
            "not a saved Cairn project"
        );
        let path = root.join(PROFILES_FILE);
        match fs::symlink_metadata(&path) {
            Ok(m) => ensure!(m.is_file(), "invalid profile file; refusing to replace"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        cairn_base::atomic_write(&path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}

/// Search trusted install/build locations. Never run Cargo or project scripts on opening a project.
pub fn runtime_dir(p: &BuildProfile) -> Result<PathBuf> {
    let triple = p.target.triple();
    let mode = p.mode.directory();
    let var = format!(
        "CAIRN_RUNTIME_{}_{}",
        triple.replace('-', "_").to_uppercase(),
        mode.to_uppercase()
    );
    if let Some(v) = std::env::var_os(&var) {
        let dir = PathBuf::from(v);
        ensure!(
            dir.is_absolute() && dir.join(p.binary()).is_file(),
            "{var} must point to an absolute directory containing {}",
            p.binary()
        );
        return Ok(dir);
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut candidates = vec![];
    if let Ok(exe) = std::env::current_exe()
        && let Some(base) = exe.parent()
    {
        let base = if base.ends_with("deps") {
            base.parent().unwrap_or(base)
        } else {
            base
        };
        candidates.push(base.join("runtimes").join(triple).join(mode));
        if p.target.host()
            && ((cfg!(debug_assertions) && p.mode == Mode::Dev)
                || (!cfg!(debug_assertions) && p.mode == Mode::Release))
        {
            candidates.push(base.to_path_buf());
        }
    }
    candidates.push(repo.join("target").join(triple).join(mode));
    if p.target.host() {
        candidates.push(repo.join("target").join(mode))
    }
    candidates.into_iter().find(|c|c.join(p.binary()).is_file()).with_context(||format!(
        "Missing {triple} {mode} {}. In Cairn's engine workspace build: cargo build --locked -p cairn-app --bin {} --target {triple}{}. Or set {var} to a matching SDK runtime directory.",p.binary(),p.cargo_bin(),if p.mode==Mode::Release{" --release"}else{""}))
}

fn check_arch(path: &Path, target: Platform) -> Result<()> {
    let mut f = fs::File::open(path)?;
    let mut h = [0u8; 64];
    f.read_exact(&mut h).context("incomplete runtime header")?;
    match target {
        Platform::Windows => {
            ensure!(&h[..2] == b"MZ", "expected a Windows PE runtime");
            f.seek(SeekFrom::Start(
                u32::from_le_bytes(h[60..64].try_into()?) as u64
            ))?;
            let mut sig = [0u8; 6];
            f.read_exact(&mut sig)?;
            ensure!(&sig == b"PE\0\0\x64\x86", "expected Windows x86-64 runtime");
        }
        Platform::Linux => ensure!(
            &h[..7] == b"\x7fELF\x02\x01\x01" && h[18..20] == [62, 0],
            "expected Linux x86-64 ELF runtime"
        ),
    }
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct Artifact {
    path: String,
    bytes: u64,
}
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    schema: u32,
    profile: String,
    target: String,
    mode: Mode,
    #[serde(default)]
    kind: BuildKind,
    entry_scene: String,
    #[serde(default)]
    managed_scripts: bool,
    launcher: String,
    assets: usize,
    artifacts: Vec<Artifact>,
}
pub struct BuildResult {
    pub directory: PathBuf,
    pub asset_count: usize,
}

fn has_enabled_managed(scene: &cairn_scene::Scene) -> bool {
    scene.entities.iter().any(|e| {
        e.script
            .as_ref()
            .is_some_and(|s| s.enabled && s.name.starts_with("cs:"))
    })
}

/// Shared admission rule for the server CLI and dedicated export. Rust/empty
/// and disabled C# are admitted; this check does not imply server script execution.
pub fn validate_dedicated_scene(scene: &cairn_scene::Scene) -> Result<()> {
    ensure!(
        !has_enabled_managed(scene),
        "C# gameplay is not implemented for the dedicated server yet. Disable enabled C# Script components or select a desktop profile."
    );
    Ok(())
}

/// Materialize the actual runtime's filesystem asset layout and optionally keep the deterministic PAK.
pub fn build_selected(root: &Path, profiles: &BuildProfiles) -> Result<BuildResult> {
    profiles.validate()?;
    let p = profiles.selected_profile()?;
    let dir = runtime_dir(p)?;
    build_with_runtime(root, p, &dir)
}
fn build_with_runtime(root: &Path, p: &BuildProfile, bin: &Path) -> Result<BuildResult> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let root = root.canonicalize()?;
    ensure!(
        root.join(crate::PROJECT_MANIFEST_FILENAME).is_file(),
        "expected saved Cairn project"
    );
    let exe = bin.join(p.binary());
    check_arch(&exe, p.target).context("runtime does not match the selected platform")?;
    if p.kind == BuildKind::DedicatedServer {
        // Reject unsupported gameplay before dependency collection can mask the
        // actual reason with an unrelated missing-script DLL error.
        let descriptor = source::read(&root, crate::PROJECT_MANIFEST_FILENAME)?;
        let (project, _) = source::project(&descriptor)?;
        let bytes = source::read(&root, &project.entry_scene)?;
        let scene = cairn_scene::next_38_save_migrations::decode(
            &bytes,
            cairn_scene::next_38_save_migrations::ReadPolicy::AllowLegacy,
        )?
        .scene;
        validate_dedicated_scene(&scene)?;
    }
    let export = root.join("export");
    match fs::create_dir(&export) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    ensure!(
        export.is_dir() && export.canonicalize()? == export,
        "export directory must be a real directory inside the project"
    );
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let out = export.join(format!("build-{}-{id}", p.name));
    fs::create_dir(&out).context("reserve a fresh output directory")?;
    (||->Result<BuildResult>{
        let roots=p.extra_assets.iter().map(String::as_str).collect::<Vec<_>>();
        let options=ExportOptions{extra_roots:&roots,database:None};
        let pkg=if p.keep_pak {export_project(&root,&out.join("package"),options)?} else {ProjectPackage::from_pak(build_pak(&root,options)?)?};
        let entry=pkg.entry_scene()?;
        let managed=has_enabled_managed(&entry);
        // Verify the exact packed snapshot as well as the preflight source.
        if p.kind==BuildKind::DedicatedServer{validate_dedicated_scene(&entry)?;}
        if managed{copy_managed_bridge(bin,&out)?;}
        pkg.materialize_new(&out.join("Game"))?;
        fs::copy(&exe,out.join(p.binary()))?;
        let companion:&[&str]=match p.kind{
            BuildKind::Desktop=>&["base","components","scene","dynamics","sound","gameplay","procedural","collab","script_core","tools","ui","render","crypto","physics","audio","scripting","blood"],
            BuildKind::DedicatedServer=>&["base","components","scene","dynamics","gameplay","procedural","collab","tools","blood"],
        };
        for stem in companion{
            let name=match p.target{Platform::Windows=>format!("cairn_{stem}.dll"),Platform::Linux=>format!("libcairn_{stem}.so")};
            let src=bin.join(&name); if src.is_file(){fs::copy(src,out.join(name))?;}
        }
        fs::write(out.join("Cairn-LICENSE.txt"),include_bytes!("../../../../LICENSE"))?;
        if p.kind==BuildKind::Desktop{
            // The player contains third-party code, whether or not a project uses it.
            fs::write(out.join("Third-party-notices.txt"),include_bytes!("../../../../third_party/NOTICES.md"))?;
            copy_upscaler(&root,bin,&out)?;
        }
        let (launcher,body)=match (p.target,p.kind){
            (Platform::Windows,BuildKind::Desktop)=>("Play.cmd","@echo off\r\nsetlocal\r\ncd /d \"%~dp0Game\" || exit /b 1\r\n\"..\\cairn-app.exe\" --project . %*\r\nexit /b %errorlevel%\r\n"),
            (Platform::Linux,BuildKind::Desktop)=>("play.sh","#!/bin/sh\nset -eu\ncd -- \"$(dirname -- \"$0\")/Game\"\nexec ../cairn-app --project . \"$@\"\n"),
            (Platform::Windows,BuildKind::DedicatedServer)=>("Server.cmd","@echo off\r\nsetlocal\r\ncd /d \"%~dp0Game\" || exit /b 1\r\n\"..\\cairn-server.exe\" --project . %*\r\nexit /b %errorlevel%\r\n"),
            (Platform::Linux,BuildKind::DedicatedServer)=>("server.sh","#!/bin/sh\nset -eu\ncd -- \"$(dirname -- \"$0\")/Game\"\nexec ../cairn-server --project . \"$@\"\n"),
        };
        let body=if managed {body.replace("--project . ","--project . --trust-project-scripts ")}else{body.to_owned()};
        fs::write(out.join(launcher),body)?;
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt;
            if p.target==Platform::Linux { for path in [launcher,p.binary()] {fs::set_permissions(out.join(path),fs::Permissions::from_mode(0o755))?;} }
        }
        let mut artifacts=vec![]; enumerate(&out,&out,&mut artifacts)?; artifacts.sort_by(|a,b|a.path.cmp(&b.path));
        let manifest=Manifest{schema:1,profile:p.name.clone(),target:p.target.triple().into(),mode:p.mode,kind:p.kind,managed_scripts:managed,entry_scene:pkg.manifest().entry_scene.clone(),launcher:launcher.into(),assets:pkg.manifest().assets.len(),artifacts};
        fs::File::create_new(out.join(MANIFEST))?.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        Ok(BuildResult{directory:out.clone(),asset_count:manifest.assets})
    })().with_context(||format!("build incomplete at {} (no earlier export modified)",out.display()))
}
/// Puts the upscaling model that the project selected beside the player, with its license.
fn copy_upscaler(root: &Path, bin: &Path, out: &Path) -> Result<()> {
    /// The same default as `cairn_render::cunny::DEFAULT_MODEL`.
    const DEFAULT: &str = "CuNNy-fast-SOFT.glsl";
    let settings = crate::project_settings::Snapshot::load(root)?.value;
    let upscaling = settings.neural_upscaling;
    if !upscaling.enabled {
        return Ok(());
    }
    let name = Some(upscaling.model.trim())
        .filter(|n| !n.is_empty())
        .unwrap_or(DEFAULT);
    let plain = |c| matches!(c, std::path::Component::Normal(_));
    ensure!(
        Path::new(name).components().all(plain),
        "the upscaling model {name} must lie in the project or beside the player"
    );
    let shared = Path::new("third_party/cunny");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = [
        root.join(name),
        root.join("upscalers").join(name),
        bin.join(shared).join(name),
        source.join(shared).join(name),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .with_context(|| {
        format!("the project uses neural upscaling, but the model {name} was not found")
    })?;
    let target = out.join(shared).join(name);
    fs::create_dir_all(target.parent().context("model folder")?)?;
    fs::copy(&found, &target)?;
    // Model files from CuNNy come with their license in the same folder.
    for license in ["LICENSE", "COPYING.GPL3", "README.md"] {
        let file = found.with_file_name(license);
        if file.is_file() {
            fs::copy(file, out.join(shared).join(license))?;
        }
    }
    Ok(())
}
fn copy_managed_bridge(bin: &Path, out: &Path) -> Result<()> {
    const FILES: [&str; 3] = [
        "Cairn.Managed.Host.dll",
        "Cairn.Managed.Host.runtimeconfig.json",
        "Cairn.Managed.Host.deps.json",
    ];
    let mut candidates = vec![];
    if let Some(p) = std::env::var_os("CAIRN_MANAGED_HOST") {
        let path = PathBuf::from(p);
        ensure!(
            path.is_absolute() && path.file_name().is_some_and(|n| n == FILES[0]),
            "CAIRN_MANAGED_HOST must identify engine-owned Cairn.Managed.Host.dll"
        );
        candidates.push(
            path.parent()
                .context("missing managed SDK directory")?
                .to_owned(),
        );
    }
    candidates.push(bin.join("managed"));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    for mode in ["Release", "Debug"] {
        candidates.push(
            repo.join("managed/Cairn.Managed.Host/bin")
                .join(mode)
                .join("net8.0"),
        );
    }
    let sdk=candidates.into_iter().find(|p|FILES.iter().all(|n|p.join(n).is_file())).context("managed C# assets require the engine-owned .NET 8 bridge; build managed/Cairn.Managed.Host first")?;
    let dst = out.join("managed");
    fs::create_dir(&dst)?;
    for name in FILES {
        fs::copy(sdk.join(name), dst.join(name))?;
    }
    Ok(())
}
fn enumerate(root: &Path, dir: &Path, out: &mut Vec<Artifact>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        let t = entry.file_type()?;
        if t.is_dir() {
            enumerate(root, &p, out)?;
        } else if t.is_file() {
            out.push(Artifact {
                path: p
                    .strip_prefix(root)?
                    .to_str()
                    .context("non-UTF8 artifact path")?
                    .replace('\\', "/"),
                bytes: entry.metadata()?.len(),
            });
        } else {
            bail!("unexpected non-file artifact {}", p.display());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "build_profile_tests.rs"]
mod tests;
