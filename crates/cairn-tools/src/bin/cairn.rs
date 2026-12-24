//! Cairn Engine command line. No Hub, shell evaluation, network service, or project code loading.
use anyhow::{Context, Result, bail, ensure};
use cairn_tools::next_50_project_export::build_profiles::{BuildProfiles, build_selected};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const HELP:&str="Cairn Engine CLI
  cairn --version
  cairn profiles <project>                List project build profiles (* = selected)
  cairn select <project> <profile>        Save the project-wide active profile
  cairn build <project> [profile]         Export a new desktop or dedicated server build
  cairn script language <project> [csharp|rust]  Get/set new source preference
  cairn script new <project> <Name>       Create an independent script source
  cairn script build <project> <file.cs>  Compile C# (Rust build remains in Code)
  cairn assets <arguments...>             Run cairn-assets (check/pack/maps/sync)
  cairn run <project> [runtime flags...]  Run a saved project without opening Hub
  cairn multiplayer host [server flags]  Launch a local gameplay server
  cairn multiplayer join [client flags]  Join local gameplay as a visible actor

<project> is a directory containing project.cairn or that file itself.
build reads a matching prebuilt desktop runtime; missing targets report the required Cargo command.";
fn project(p: &std::ffi::OsStr) -> Result<PathBuf> {
    let p = Path::new(p)
        .canonicalize()
        .context("project path does not exist")?;
    let root = if p.is_dir() {
        p
    } else {
        ensure!(
            p.file_name().unwrap_or_default() == cairn_tools::PROJECT_MANIFEST_FILENAME,
            "expected project.cairn"
        );
        p.parent().context("missing project root")?.to_owned()
    };
    let _ = cairn_tools::ProjectManifest::load(&root)?;
    Ok(root)
}
fn named(arg: &std::ffi::OsStr) -> Result<String> {
    arg.to_str()
        .context("expected UTF-8 profile name")
        .map(ToOwned::to_owned)
}
fn sibling(name: &str, args: &[OsString]) -> Result<ExitCode> {
    let file =
        std::env::current_exe()?.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let exit = Command::new(&file).args(args).status().with_context(|| {
        format!(
            "could not launch {} (install the full Cairn distribution)",
            file.display()
        )
    })?;
    Ok(if exit.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(
            exit.code()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| *n > 0)
                .unwrap_or(1),
        )
    })
}
fn run(a: Vec<OsString>) -> Result<ExitCode> {
    match a.first().and_then(|v| v.to_str()) {
        None | Some("--help" | "-h" | "help") => println!("{HELP}"),
        Some("--version" | "-V" | "version") => {
            println!("Cairn Engine {}", env!("CARGO_PKG_VERSION"))
        }
        Some("script") if a.len() >= 3 => {
            use cairn_tools::{ProjectManifest, ScriptLanguage, managed_authoring};
            let root = project(&a[2])?;
            match a[1].to_str() {
                Some("language") if (3..=4).contains(&a.len()) => {
                    let language = if let Some(value) = a.get(3) {
                        let language = match value.to_str() {
                            Some("csharp") => ScriptLanguage::CSharp,
                            Some("rust") => ScriptLanguage::Rust,
                            _ => bail!("expected csharp or rust"),
                        };
                        ProjectManifest::set_script_language(&root, language)?;
                        language
                    } else {
                        ProjectManifest::load(&root)?.script_language
                    };
                    println!("New scripts: {}", language.label());
                }
                Some("new") if a.len() == 4 => {
                    let name = named(&a[3])?;
                    let lang = ProjectManifest::load(&root)?.script_language;
                    let (relative, _) = managed_authoring::create_source(&root, lang, &name)?;
                    println!("Created {relative}");
                }
                Some("build") if a.len() == 4 => {
                    let path = a[3]
                        .to_str()
                        .context("expected UTF-8 project-relative path")?;
                    let built = managed_authoring::compile(&root, path)?;
                    print!("{}", built.stdout);
                    eprint!("{}", built.stderr);
                    println!("Compiled {}", built.artifact.display());
                }
                _ => bail!("use script language, script new or script build"),
            }
        }
        Some("assets") => return sibling("cairn-assets", &a[1..]),
        Some("multiplayer") if a.len() >= 2 => {
            if a[1].to_str() == Some("host") {
                return sibling("cairn-server", &a[2..]);
            }
            let flag = match a[1].to_str() {
                Some("join") => "--join",
                _ => bail!("use multiplayer host or multiplayer join"),
            };
            let mut args = vec![flag.into()];
            args.extend_from_slice(&a[2..]);
            return sibling("cairn-app", &args);
        }
        Some("run") if a.len() >= 2 => {
            let mut args = vec!["--project".into(), project(&a[1])?.into_os_string()];
            args.extend_from_slice(&a[2..]);
            return sibling("cairn-app", &args);
        }
        Some("profiles") if a.len() == 2 => {
            let cfg = BuildProfiles::load(&project(&a[1])?)?;
            for p in &cfg.profiles {
                println!(
                    "{} {}   {}   {:?}   {:?}",
                    if cfg.selected == p.name { "*" } else { " " },
                    p.name,
                    p.target.triple(),
                    p.mode,
                    p.kind
                );
            }
        }
        Some("select") if a.len() == 3 => {
            let root = project(&a[1])?;
            let mut cfg = BuildProfiles::load(&root)?;
            cfg.selected = named(&a[2])?;
            cfg.save(&root)?;
            println!("Selected: {}", cfg.selected);
        }
        Some("build") if (2..=3).contains(&a.len()) => {
            let root = project(&a[1])?;
            let mut cfg = BuildProfiles::load(&root)?;
            if let Some(name) = a.get(2) {
                cfg.selected = named(name)?;
            }
            let out = build_selected(&root, &cfg)?;
            println!(
                "Built {}: {} ({} assets)",
                cfg.selected,
                out.directory.display(),
                out.asset_count
            );
        }
        _ => bail!("unknown command or incorrect arguments\n\n{HELP}"),
    }
    Ok(ExitCode::SUCCESS)
}
fn main() -> ExitCode {
    match run(std::env::args_os().skip(1).collect()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("cairn: {e:#}");
            ExitCode::FAILURE
        }
    }
}
