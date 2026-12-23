<#
.SYNOPSIS
  Package an already-built Cairn Windows x64 release, optionally building the NSIS installer.
.DESCRIPTION
  Build the workspace with cargo build --workspace --locked --release first. The package
  contains the named product binaries, not every stray EXE/DLL left in target/release.
  An existing output is never overwritten: use -OutputDirectory for a separate release.
#>
[CmdletBinding()]
param(
    [ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [switch]$BuildInstaller,
    [string]$MakensisPath,
    [string]$OutputDirectory
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$release = Join-Path $repo 'target\release'
$manifest = Get-Content -LiteralPath (Join-Path $repo 'Cargo.toml') -Raw
$m = [regex]::Match($manifest, '(?ms)^\[workspace\.package\]\s*.*?^version\s*=\s*"(\d+\.\d+\.\d+)"')
if (!$m.Success) { throw 'Expected a release version under workspace.package in Cargo.toml.' }
$workspaceVersion = $m.Groups[1].Value
if ($Version -and $Version -ne $workspaceVersion) { throw "Requested $Version but the workspace is $workspaceVersion." }
$Version = $workspaceVersion
if (!$OutputDirectory) { $OutputDirectory = Join-Path $repo 'dist' }
$out = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Force -Path $out | Out-Null
$stage = Join-Path $out ('stage-' + $Version + '-' + [guid]::NewGuid().ToString('N'))
$zip = Join-Path $out 'cairn-windows-x86_64.zip'
$setup = Join-Path $out "CairnEngine-Setup-$Version.exe"
if ((Test-Path -LiteralPath $zip) -or ($BuildInstaller -and (Test-Path -LiteralPath $setup))) {
    throw 'Output already exists. Choose a fresh -OutputDirectory; no earlier release was modified.'
}
$exes = 'cairn-hub.exe','cairn-editor.exe','cairn-app.exe','cairn-mcp.exe','cairn-assets.exe'
$dlls = ('base','components','scene','dynamics','sound','gameplay','procedural','collab',
  'script_core','tools','ui','render','crypto','physics','audio','scripting') | ForEach-Object { "cairn_$_.dll" }
$payload = @($exes) + @($dlls)
foreach ($name in $payload) {
    if (!(Test-Path -LiteralPath (Join-Path $release $name) -PathType Leaf)) {
        throw "Missing release artifact: $name. Run cargo build --workspace --locked --release."
    }
}
if ($BuildInstaller) {
    if (!$MakensisPath) {
        $which = Get-Command makensis.exe -ErrorAction SilentlyContinue
        if ($which) { $MakensisPath = $which.Source }
        else {
            foreach ($dir in [Environment]::GetFolderPath('ProgramFilesX86'),[Environment]::GetFolderPath('ProgramFiles')) {
                if (!$dir) { continue }
                $candidate = Join-Path $dir 'NSIS\makensis.exe'
                if (Test-Path -LiteralPath $candidate -PathType Leaf) { $MakensisPath = $candidate; break }
            }
        }
    }
    if (!$MakensisPath -or !(Test-Path -LiteralPath $MakensisPath -PathType Leaf)) {
        throw 'NSIS compiler not found; install NSIS or use -MakensisPath.'
    }
}
New-Item -ItemType Directory -Path $stage | Out-Null
foreach ($name in $payload) { Copy-Item -LiteralPath (Join-Path $release $name) -Destination $stage }
Copy-Item -LiteralPath (Join-Path $repo 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'licenses\Inter-OFL.txt') -Destination $stage
$sampleSource = Join-Path $repo 'examples\salt-upland'
$sample = Join-Path $stage 'examples\salt-upland'
New-Item -ItemType Directory -Path (Join-Path $sample 'materials\terrain') -Force | Out-Null
foreach ($f in 'project.cairn','README.md','upland.cairn','upland-plain.cairn','upland-sedge.cairn',
   'upland.bin','upland.gltf','sedge.bin','sedge.gltf','materials\terrain\layers.json',
   'materials\terrain\grass.png','materials\terrain\rock.png','materials\terrain\sand.png','materials\terrain\snow.png') {
    Copy-Item -LiteralPath (Join-Path $sampleSource $f) -Destination (Join-Path $sample $f)
}
@"
Cairn Engine $Version | Windows x64

Open cairn-hub.exe to create or open a project. Open the bundled example in the editor:
  cairn-editor.exe --project examples\salt-upland
Or run it in the standalone Player:
  cairn-app.exe --project examples\salt-upland

The Windows build requires a supported graphics driver and the Microsoft Visual C++
x64 runtime. If VCRUNTIME140.dll is missing, use the official Microsoft redistributable.
The installer runs as the current user. The ZIP is portable; extract it before running.
Engine license: LICENSE.txt. Bundled Inter font: Inter-OFL.txt.
"@ | Set-Content -LiteralPath (Join-Path $stage 'README-Windows.txt') -Encoding utf8
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
if ($BuildInstaller) {
    & $MakensisPath /V2 "/DVERSION=$Version" "/DDIST_DIR=$stage" "/DOUT_FILE=$setup" "/DLICENSE_FILE=$repo\LICENSE" (Join-Path $PSScriptRoot 'cairn-installer.nsi')
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $setup -PathType Leaf)) { throw "NSIS failed (code $LASTEXITCODE)." }
}
Write-Host "Staging directory: $stage"
Write-Host "Portable archive: $zip"
if ($BuildInstaller) { Write-Host "Installer: $setup" }
