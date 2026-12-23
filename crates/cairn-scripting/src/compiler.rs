use super::{ScriptCompileResult, ScriptManifest, dylib_extension};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn compile(
    manifest: &ScriptManifest,
    sdk_rlib: &Path,
) -> io::Result<ScriptCompileResult> {
    if !manifest.is_compatible() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "script '{}' targets ABI {}, expected {}",
                manifest.name,
                manifest.abi_version,
                super::SCRIPT_ABI_VERSION,
            ),
        ));
    }

    let destination = &manifest.library_path;
    let library_name = destination.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "missing script library filename",
        )
    })?;
    if !destination
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(dylib_extension()))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("script library path must end in .{}", dylib_extension()),
        ));
    }

    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let staging = BuildDirectory::create(parent)?;
    let artifact = staging.0.join(library_name);
    let mut sdk_arg = OsString::from("cairn_sdk=");
    sdk_arg.push(sdk_rlib);

    let mut command = Command::new("rustc");
    command
        .args([
            "--edition=2024",
            "--crate-name=cairn_game_script",
            "--crate-type=cdylib",
            "-O",
            "--extern",
        ])
        .arg(sdk_arg)
        .arg("-o")
        .arg(&artifact)
        .arg("--")
        .arg(&manifest.source_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let output = command.output().map_err(|err| {
        io::Error::new(
            err.kind(),
            format!(
                "could not start rustc for {}: {err}",
                manifest.source_path.display()
            ),
        )
    })?;

    let output_dll = if output.status.success() {
        fs::rename(artifact, destination).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!(
                    "could not install script library {}: {err}",
                    destination.display()
                ),
            )
        })?;
        Some(destination.to_path_buf())
    } else {
        None
    };

    Ok(ScriptCompileResult {
        success: output.status.success(),
        output_dll,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

struct BuildDirectory(PathBuf);

impl BuildDirectory {
    fn create(parent: &Path) -> io::Result<Self> {
        static NEXT_BUILD: AtomicU64 = AtomicU64::new(0);
        loop {
            let sequence = NEXT_BUILD.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(
                ".cairn-script-build-{}-{sequence}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for BuildDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_script_template;

    #[test]
    fn native_rebuild_preserves_last_good_library_and_recovers() {
        let temp = BuildDirectory::create(&std::env::temp_dir()).unwrap();
        let project = temp.0.join("Script project");
        fs::create_dir(&project).unwrap();
        let sdk_source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cairn-sdk/src/lib.rs");
        let sdk_rlib = project.join("libcairn_sdk.rlib");
        let sdk_build = Command::new("rustc")
            .args([
                "--edition=2024",
                "--crate-name=cairn_sdk",
                "--crate-type=rlib",
            ])
            .arg("-o")
            .arg(&sdk_rlib)
            .arg(sdk_source)
            .output()
            .unwrap();
        assert!(
            sdk_build.status.success(),
            "{}",
            String::from_utf8_lossy(&sdk_build.stderr)
        );

        let manifest = ScriptManifest::new(
            "Spinner",
            project.join("Spinner.rs"),
            project.join(format!("scripts/out/Spinner.{}", dylib_extension())),
        );
        let template = default_script_template("Spinner");
        fs::write(&manifest.source_path, &template).unwrap();

        let first = manifest.compile(&sdk_rlib).unwrap();
        assert!(first.success, "{}", first.stderr);
        assert_eq!(first.output_dll.as_ref(), Some(&manifest.library_path));
        let last_good = fs::read(&manifest.library_path).unwrap();
        assert!(!last_good.is_empty());

        fs::write(
            &manifest.source_path,
            "compile_error!(\"invalid authored script\");",
        )
        .unwrap();
        let failed = manifest.compile(&sdk_rlib).unwrap();
        assert!(!failed.success);
        assert!(failed.output_dll.is_none());
        assert!(
            failed.stderr.contains("invalid authored script"),
            "{}",
            failed.stderr
        );
        assert_eq!(fs::read(&manifest.library_path).unwrap(), last_good);

        fs::write(&manifest.source_path, template.replace("45.0", "90.0")).unwrap();
        let fixed = manifest.compile(&sdk_rlib).unwrap();
        assert!(fixed.success, "{}", fixed.stderr);
        assert_ne!(fs::read(&manifest.library_path).unwrap(), last_good);

        let output_dir = manifest.library_path.parent().unwrap();
        assert_eq!(fs::read_dir(output_dir).unwrap().count(), 1);
    }
}
