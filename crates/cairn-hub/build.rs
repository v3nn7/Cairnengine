use std::{env, path::PathBuf, process::Command};

// Cargo can find link.exe outside a Developer Command Prompt, but rc.exe
// is often only on disk in the versioned Windows SDK directory.
fn sdk_rc() -> Option<PathBuf> {
    let bin = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    bin.read_dir()
        .ok()?
        .flatten()
        .map(|d| d.path().join(arch).join("rc.exe"))
        .filter(|rc| rc.is_file())
        .max()
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=assets/cairn-hub.ico");
    println!("cargo:rerun-if-changed=assets/cairn-hub.rc");
    println!("cargo:rerun-if-env-changed=RC");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let script = "assets/cairn-hub.rc";
    let rc = env::var_os("RC").map(PathBuf::from);
    let (resource, result) = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let obj = out.join("cairn-hub.o");
        let status = Command::new(rc.unwrap_or_else(|| "windres".into()))
            .args(["-i", script, "-O", "coff", "-o"])
            .arg(&obj)
            .status();
        (obj, status)
    } else {
        let res = out.join("cairn-hub.res");
        let status = Command::new(rc.or_else(sdk_rc).unwrap_or_else(|| "rc.exe".into()))
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg(script)
            .status();
        (res, status)
    };
    assert!(
        result
            .expect("Windows resource compiler (set RC to its path)")
            .success(),
        "failed to compile the Cairn Hub icon"
    );
    println!("cargo:rustc-link-arg-bin=cairn-hub={}", resource.display());
}
