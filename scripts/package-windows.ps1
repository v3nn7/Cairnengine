<#
.SYNOPSIS
    Packages Cairn Engine Windows release binaries, workspace DLLs, and Rust std-*.dll.

.DESCRIPTION
    Copies `std-*.dll` from `$(rustc --print target-libdir)`, all `target/release/*.dll`,
    and all `target/release/*.exe` into `dist/cairn-windows-x86_64/`, then creates
    `dist/cairn-windows-x86_64.zip`. Optionally invokes NSIS (`makensis.exe`) on
    `scripts/cairn-installer.nsi` when `-BuildInstaller` is specified.

.PARAMETER Version
    Version string passed to the NSIS installer when `-BuildInstaller` is set.

.PARAMETER BuildInstaller
    Invoke `makensis.exe` on `scripts/cairn-installer.nsi` after creating the zip archive.

.PARAMETER MakensisPath
    Optional explicit path to `makensis.exe`. When omitted, searches `PATH` and standard
    NSIS install locations.
#>
[CmdletBinding()]
param(
    [string]$Version = "0.1.0",
    [switch]$BuildInstaller,
    [string]$MakensisPath = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ReleaseDir = Join-Path $RepoRoot "target\release"
$DistRoot = Join-Path $RepoRoot "dist"
$PackageName = "cairn-windows-x86_64"
$StageDir = Join-Path $DistRoot $PackageName
$ZipPath = Join-Path $DistRoot "$PackageName.zip"

$ExpectedDlls = @(
    "cairn_core.dll",
    "cairn_render.dll",
    "cairn_crypto.dll",
    "cairn_physics.dll",
    "cairn_audio.dll",
    "cairn_scripting.dll"
)
$ExpectedExes = @(
    "cairn-hub.exe",
    "cairn-editor.exe",
    "cairn-app.exe",
    "cairn-mcp.exe"
)

if (-not (Test-Path -Path $ReleaseDir -PathType Container)) {
    throw "Release directory not found: $ReleaseDir. Run 'cargo build --workspace --release' first."
}

$targetLibDirOutput = & rustc --print target-libdir
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($targetLibDirOutput)) {
    throw "Failed to resolve rustc target-libdir via 'rustc --print target-libdir'."
}
$TargetLibDir = ($targetLibDirOutput | Select-Object -First 1).Trim()
if (-not (Test-Path -Path $TargetLibDir -PathType Container)) {
    throw "rustc target-libdir does not exist: $TargetLibDir"
}

$StdDlls = @(Get-ChildItem -Path $TargetLibDir -Filter "std-*.dll" -File)
if ($StdDlls.Count -eq 0) {
    throw "No std-*.dll found in rustc target-libdir: $TargetLibDir"
}

$WorkspaceDlls = @(Get-ChildItem -Path $ReleaseDir -Filter "*.dll" -File)
if ($WorkspaceDlls.Count -eq 0) {
    throw "No *.dll files found in $ReleaseDir"
}

$WorkspaceExes = @(Get-ChildItem -Path $ReleaseDir -Filter "*.exe" -File)
if ($WorkspaceExes.Count -eq 0) {
    throw "No *.exe files found in $ReleaseDir"
}

# Prepare a clean staging directory
if (Test-Path -Path $StageDir) {
    Remove-Item -Path $StageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

# Copy Rust std runtime DLL(s)
foreach ($dll in $StdDlls) {
    Copy-Item -Path $dll.FullName -Destination $StageDir -Force
}

# Copy all workspace DLLs
foreach ($dll in $WorkspaceDlls) {
    Copy-Item -Path $dll.FullName -Destination $StageDir -Force
}

# Copy all workspace executables
foreach ($exe in $WorkspaceExes) {
    Copy-Item -Path $exe.FullName -Destination $StageDir -Force
}

# Warn if any expected artifacts are absent
foreach ($name in $ExpectedDlls) {
    if (-not (Test-Path -Path (Join-Path $StageDir $name) -PathType Leaf)) {
        Write-Warning "Expected DLL not found in $ReleaseDir`: $name"
    }
}
foreach ($name in $ExpectedExes) {
    if (-not (Test-Path -Path (Join-Path $StageDir $name) -PathType Leaf)) {
        Write-Warning "Expected EXE not found in $ReleaseDir`: $name"
    }
}

# Create zip archive
if (Test-Path -Path $ZipPath) {
    Remove-Item -Path $ZipPath -Force
}
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -Force

Write-Host "Packaged Windows distribution:"
Write-Host "  target-libdir : $TargetLibDir"
Write-Host "  std-*.dll     : $($StdDlls.Name -join ', ')"
Write-Host "  workspace DLL : $($WorkspaceDlls.Name -join ', ')"
Write-Host "  executables   : $($WorkspaceExes.Name -join ', ')"
Write-Host "  staging dir   : $StageDir"
Write-Host "  zip archive   : $ZipPath"

if ($BuildInstaller) {
    $ResolvedMakensis = $null
    if (-not [string]::IsNullOrWhiteSpace($MakensisPath)) {
        if (-not (Test-Path -Path $MakensisPath -PathType Leaf)) {
            throw "Specified MakensisPath does not exist: $MakensisPath"
        }
        $ResolvedMakensis = (Resolve-Path $MakensisPath).Path
    } else {
        $cmd = Get-Command "makensis.exe" -ErrorAction SilentlyContinue
        if ($null -ne $cmd) {
            $ResolvedMakensis = $cmd.Source
        } else {
            $candidates = @()
            if (${env:ProgramFiles(x86)}) {
                $candidates += Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"
            }
            if ($env:ProgramFiles) {
                $candidates += Join-Path $env:ProgramFiles "NSIS\makensis.exe"
            }
            foreach ($candidate in $candidates) {
                if (Test-Path -Path $candidate -PathType Leaf) {
                    $ResolvedMakensis = $candidate
                    break
                }
            }
        }
    }

    if ([string]::IsNullOrWhiteSpace($ResolvedMakensis)) {
        throw "makensis.exe not found. Install NSIS or pass -MakensisPath <path-to-makensis.exe>."
    }

    $NsiScript = Join-Path $RepoRoot "scripts\cairn-installer.nsi"
    $LicenseFile = Join-Path $RepoRoot "LICENSE"
    $InstallerOut = Join-Path $DistRoot "CairnEngine-Setup-$Version.exe"

    if (-not (Test-Path -Path $NsiScript -PathType Leaf)) {
        throw "NSIS script not found: $NsiScript"
    }

    Write-Host "Building NSIS installer using: $ResolvedMakensis"
    & $ResolvedMakensis `
        "/DVERSION=$Version" `
        "/DDIST_DIR=$StageDir" `
        "/DOUT_FILE=$InstallerOut" `
        "/DLICENSE_FILE=$LicenseFile" `
        $NsiScript
    if ($LASTEXITCODE -ne 0) {
        throw "makensis.exe failed with exit code $LASTEXITCODE"
    }

    Write-Host "  installer     : $InstallerOut"
}
