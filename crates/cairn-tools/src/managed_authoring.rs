//! Offline C# source compiler for Cairn's managed ABI. Generated MSBuild project
//! contains only the chosen local source file and the engine-owned SDK reference.
use anyhow::{Context, Result, ensure};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
const MAX_SOURCE: u64 = 1024 * 1024;
const MAX_DLL: u64 = 32 * 1024 * 1024;
const HOST: &str = "Cairn.Managed.Host.dll";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// Exact simple type/class name shared by the editor binding and assembly file.
pub fn valid_name(name: &str) -> bool {
    name.len() <= 96
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
/// Neutral, visible starter; compiles as an independent script without packages.
pub fn template(name: &str) -> Result<String> {
    ensure!(valid_name(name), "C# script needs a simple identifier");
    Ok(format!(
        "using Cairn.Managed;\n\npublic sealed class {name} : Behaviour\n{{\n    public override void Start(in Frame frame) {{ }}\n\n    public override TransformDelta Update(in Frame frame)\n    {{\n        var motion = TransformDelta.Identity;\n        // Sample movement; remove this line for an empty behaviour.\n        motion.PositionOffset.X = frame.DeltaTime;\n        return motion;\n    }}\n\n    public override void Destroy() {{ }}\n}}\n"
    ))
}
/// Create an independent script without replacing existing sources.
pub fn source_template(language: crate::ScriptLanguage, name: &str) -> Result<String> {
    ensure!(valid_name(name), "script needs a simple identifier");
    match language {
        crate::ScriptLanguage::CSharp => template(name),
        crate::ScriptLanguage::Rust => Ok(r#"use cairn_sdk::prelude::*;

#[unsafe(no_mangle)]
pub extern "C" fn cairn_script_abi_version() -> u32 {
    CAIRN_SCRIPT_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn cairn_on_start(_entity_id: u64) {}

#[unsafe(no_mangle)]
pub extern "C" fn cairn_on_update(ctx: ScriptTickContext) -> ScriptTransformDelta {
    let mut delta = ScriptTransformDelta::default();
    delta.rotate_deg(Vec3::new(0.0, ctx.dt * 45.0, 0.0));
    delta
}
"#
        .into()),
    }
}
pub fn create_source(
    root: &Path,
    language: crate::ScriptLanguage,
    name: &str,
) -> Result<(String, String)> {
    let code = source_template(language, name)?;
    let relative = format!("scripts/{name}.{}", language.extension());
    let path = script_path(root, &relative, true)?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    file.write_all(code.as_bytes())?;
    Ok((relative, code))
}

/// Resolve a Rust or C# project-relative source (never an external path).
/// Parent directories are checked before creation; existing linked sources are
/// rejected to avoid accidentally editing another file.
pub fn script_path(root: &Path, raw: &str, create_parent: bool) -> Result<PathBuf> {
    let root = root.canonicalize().context("resolve project root")?;
    let raw = raw.replace('\\', "/");
    let relative = Path::new(&raw);
    let ext = relative
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    ensure!(
        matches!(ext, "rs" | "cs"),
        "script source extension must be .rs or .cs"
    );
    let mut segments = relative.components().collect::<Vec<_>>();
    ensure!(
        !segments.is_empty() && segments.iter().all(|s| matches!(s, Component::Normal(_))),
        "script path must be relative to a project directory"
    );
    let name = segments.pop().unwrap();
    let mut dir = root.clone();
    for piece in segments {
        dir.push(piece.as_os_str());
        match fs::symlink_metadata(&dir) {
            Ok(m) => {
                ensure!(
                    m.is_dir() && !m.file_type().is_symlink(),
                    "script parent is not a real project directory"
                );
            }
            Err(e) if e.kind() == ErrorKind::NotFound && create_parent => fs::create_dir(&dir)?,
            Err(e) => return Err(e.into()),
        }
        let p = dir.canonicalize()?;
        ensure!(p.starts_with(&root), "script directory escapes the project");
        dir = p;
    }
    let file = dir.join(name.as_os_str());
    match fs::symlink_metadata(&file) {
        Ok(m) => ensure!(
            m.is_file() && !m.file_type().is_symlink() && file.canonicalize()?.starts_with(&root),
            "script source is not a project file"
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(file)
}
fn sdk() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("CAIRN_MANAGED_HOST") {
        let path = PathBuf::from(path);
        ensure!(
            path.is_absolute() && path.is_file() && path.file_name().is_some_and(|n| n == HOST),
            "invalid CAIRN_MANAGED_HOST"
        );
        return Ok(path);
    }
    let mut c = vec![];
    if let Ok(e) = std::env::current_exe()
        && let Some(base) = e.parent()
    {
        c.push(base.join("managed").join(HOST));
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    for mode in ["Release", "Debug"] {
        c.push(
            repo.join("managed/Cairn.Managed.Host/bin")
                .join(mode)
                .join("net8.0")
                .join(HOST),
        );
    }
    c.into_iter()
        .find(|p| p.is_file())
        .context("managed SDK is missing; build managed/Cairn.Managed.Host first")
}
fn xml(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self> {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let base = std::env::temp_dir().canonicalize()?;
        let root = base.join(format!(
            "cairn_csharp_{}_{}_{}",
            std::process::id(),
            id,
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root)?;
        Ok(Self(root))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub struct ManagedCompileResult {
    pub artifact: PathBuf,
    pub stdout: String,
    pub stderr: String,
}
/// Build only the saved .cs source, publishing the final DLL only after dotnet
/// succeeds. No discovery/execution of a project-provided MSBuild file.
pub fn compile(root: &Path, relative: &str) -> Result<ManagedCompileResult> {
    let root = root.canonicalize()?;
    let source = script_path(&root, relative, false)?;
    ensure!(
        source.extension().is_some_and(|s| s == "cs"),
        "expected a C# source file"
    );
    let name = source
        .file_stem()
        .and_then(|s| s.to_str())
        .context("invalid script name")?;
    ensure!(
        valid_name(name),
        "C# source file name must be a simple type identifier"
    );
    let src = fs::File::open(&source)?;
    let mut bytes = Vec::new();
    src.take(MAX_SOURCE + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= MAX_SOURCE,
        "C# source is empty or over 1 MiB"
    );
    std::str::from_utf8(&bytes).context("C# source must be UTF-8")?;
    let bridge = sdk()?;
    let bridge = xml(bridge.to_str().context("managed SDK path must be UTF-8")?);
    let stage = Scratch::new()?;
    fs::write(stage.0.join("Script.cs"), &bytes)?;
    let csproj = format!(
        "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net8.0</TargetFramework><AssemblyName>{name}.cs</AssemblyName><EnableDefaultCompileItems>false</EnableDefaultCompileItems><NuGetAudit>false</NuGetAudit></PropertyGroup><ItemGroup><Compile Include=\"Script.cs\"/><Reference Include=\"Cairn.Managed.Host\"><HintPath>{bridge}</HintPath></Reference></ItemGroup></Project>"
    );
    fs::write(stage.0.join("Script.csproj"), csproj)?;
    fs::write(
        stage.0.join("NuGet.Config"),
        "<configuration><packageSources><clear /></packageSources></configuration>",
    )?;
    let out = stage.0.join("out");
    let mut cmd = Command::new("dotnet");
    cmd.current_dir(&stage.0)
        .args([
            "build",
            "Script.csproj",
            "--configfile",
            "NuGet.Config",
            "-c",
            "Release",
            "--nologo",
            "-p:ImportDirectoryBuildProps=false",
            "-p:ImportDirectoryBuildTargets=false",
            "-o",
        ])
        .arg(&out);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let result = cmd
        .output()
        .context("dotnet SDK unavailable; install a compatible .NET SDK")?;
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&result.stderr).into_owned();
    ensure!(
        result.status.success(),
        "C# compilation failed; previous DLL retained:\n{}\n{}",
        stdout.trim(),
        stderr.trim()
    );
    let generated = out.join(format!("{name}.cs.dll"));
    let file = fs::File::open(&generated).context("compiler did not produce managed DLL")?;
    let mut dll = Vec::new();
    file.take(MAX_DLL + 1).read_to_end(&mut dll)?;
    ensure!(
        dll.len() >= 64 && dll.len() as u64 <= MAX_DLL && &dll[..2] == b"MZ",
        "invalid compiler DLL"
    );
    let scripts = root.join("scripts");
    // Make the standard output hierarchy with the same project-relative checks
    // used for source files, without constructing/executing a shell command.
    let safe = script_path(&root, "scripts/out/cairn_output_probe.cs", true)?;
    let output = safe
        .parent()
        .context("invalid output directory")?
        .join(format!("{name}.cs.dll"));
    ensure!(
        output.starts_with(scripts.canonicalize()?),
        "output must remain in scripts/out"
    );
    if let Ok(m) = fs::symlink_metadata(&output) {
        ensure!(
            m.is_file() && !m.file_type().is_symlink(),
            "existing output is not a regular DLL"
        );
    }
    cairn_base::atomic_write(&output, &dll)?;
    Ok(ManagedCompileResult {
        artifact: output,
        stdout,
        stderr,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_and_templates_are_project_scoped() -> Result<()> {
        let t = Scratch::new()?;
        assert!(script_path(&t.0, "../Escape.cs", true).is_err());
        assert!(script_path(&t.0, "/Escape.cs", true).is_err());
        let p = script_path(&t.0, "scripts/Hello.cs", true)?;
        assert!(p.starts_with(t.0.canonicalize()?));
        assert!(template("Hello")?.contains("class Hello"));
        assert!(template("bad/type").is_err());
        Ok(())
    }
    #[test]
    fn language_switch_keeps_sources_and_unknown_manifest_fields() -> Result<()> {
        use crate::{ProjectManifest, ScriptLanguage};
        let t = Scratch::new()?;
        ProjectManifest::new("Authoring").save(&t.0)?;
        let (managed, code) = create_source(&t.0, ScriptLanguage::CSharp, "Sample")?;
        assert!(create_source(&t.0, ScriptLanguage::CSharp, "Sample").is_err());
        let file = t.0.join(crate::PROJECT_MANIFEST_FILENAME);
        let mut raw: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        raw["future_metadata"] = serde_json::json!({"keep":true});
        fs::write(&file, serde_json::to_vec(&raw)?)?;
        ProjectManifest::set_script_language(&t.0, ScriptLanguage::Rust)?;
        assert_eq!(
            ProjectManifest::load(&t.0)?.script_language,
            ScriptLanguage::Rust
        );
        let after: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        assert_eq!(after["future_metadata"], raw["future_metadata"]);
        assert_eq!(fs::read_to_string(t.0.join(managed))?, code);
        let (rust, _) = create_source(&t.0, ScriptLanguage::Rust, "Sample")?;
        assert!(rust.ends_with(".rs"));
        Ok(())
    }

    #[test]
    #[ignore = "requires local .NET SDK and built engine bridge"]
    fn real_compiler_keeps_previous_dll_on_failure() -> Result<()> {
        let t = Scratch::new()?;
        let path = script_path(&t.0, "scripts/Hello.cs", true)?;
        fs::write(&path, template("Hello")?)?;
        let first = compile(&t.0, "scripts/Hello.cs")?;
        let before = fs::read(&first.artifact)?;
        fs::write(&path, b"public invalid script")?;
        assert!(compile(&t.0, "scripts/Hello.cs").is_err());
        assert_eq!(fs::read(&first.artifact)?, before);
        Ok(())
    }
}
