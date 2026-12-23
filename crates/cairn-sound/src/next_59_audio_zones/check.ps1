#requires -Version 7.3
# Offline rustc harness. No Cargo invocation, downloads or writes to the workspace target.
$ErrorActionPreference = 'Stop'
$cache = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$glam = Get-ChildItem -Path "$cache/registry/src/*/glam-0.29.3/src/lib.rs" -File |
    Select-Object -First 1
if (!$glam) { throw 'Expected glam 0.29.3 in the local registry source cache' }

# A new private directory makes concurrent runs independent.
$work = Join-Path $PSScriptRoot ('.test59-' + [guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $work)
$oldTemp, $oldTmp, $oldTmpDir = $env:TEMP, $env:TMP, $env:TMPDIR
Push-Location -LiteralPath $work
try {
    $env:TEMP = $env:TMP = $env:TMPDIR = $work
    rustc --edition=2021 --crate-name glam --crate-type=rlib --cfg 'feature="std"' --cap-lints allow -C debuginfo=0 --out-dir . $glam.FullName
    if ($LASTEXITCODE -ne 0) { throw 'Could not compile cached glam' }

    # Exclude serde derives and unrelated upstream tests only in temporary copies.
    foreach ($name in 'acoustics.rs', 'audio_mixer.rs') {
        $raw = Get-Content -LiteralPath "../../$name" -Raw
        $body = ($raw -split '(?m)^#\[cfg\(test\)\]\s*mod tests', 2)[0]
        $body = $body.Replace('use serde::{Deserialize, Serialize};', '').Replace(', Serialize, Deserialize', '')
        Set-Content -LiteralPath $name -Value $body -Encoding utf8NoBOM
    }

    # Only the scene is a fixture. The actual EnvironmentProbe does the intersections.
    @'
#![allow(dead_code)]
extern crate self as cairn_scene;
mod scene {
    use glam::{Vec3, Mat4};
    #[derive(Default)]
    pub struct Scene { pub entities: Vec<Entity> }
    pub struct BoxColliderComponent { pub is_trigger: bool, pub center: Vec3, pub size: Vec3 }
    pub struct Entity {
        pub id: u64,
        pub parent_id: Option<u64>,
        pub box_collider: Option<BoxColliderComponent>,
        position: Vec3,
    }
    impl Entity {
        pub fn model_matrix(&self) -> Mat4 { Mat4::from_translation(self.position) }
    }
    impl Scene {
        pub fn add_cube(&mut self, _: &str, position: Vec3) -> u64 {
            let id = self.entities.len() as u64;
            self.entities.push(Entity { id, position, parent_id: None, box_collider: None });
            id
        }
        pub fn world_matrix(&self, _: u64) -> Mat4 { panic!("fixture has no parents") }
    }
}
mod acoustics;
mod audio_mixer;
#[path = "../../environment.rs"]
mod environment;
#[path = "../mod.rs"]
mod next_59_audio_zones;
'@ | Set-Content -LiteralPath 'check.rs' -Encoding utf8NoBOM

    rustc --edition=2024 --test check.rs --extern glam=libglam.rlib -C debuginfo=0 --out-dir .
    if ($LASTEXITCODE -ne 0) { throw 'Isolated compilation failed' }
    $bin = if ($IsWindows) { './check.exe' } else { './check' }
    & $bin --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw 'Isolated tests failed' }
} finally {
    Pop-Location
    $env:TEMP, $env:TMP, $env:TMPDIR = $oldTemp, $oldTmp, $oldTmpDir
    # Remove only known outputs in our newly created directory. Never recurse.
    foreach ($file in 'check', 'check.exe', 'check.pdb', 'check.rs', 'acoustics.rs', 'audio_mixer.rs', 'libglam.rlib') {
        $item = Join-Path $work $file
        if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
    }
    if (!(Get-ChildItem -LiteralPath $work -Force)) { [IO.Directory]::Delete($work) }
}
