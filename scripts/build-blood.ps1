<#
.SYNOPSIS
  Build the optional Blood compute kernels and place them beside the engine binaries.
.DESCRIPTION
  Needs Blood 0.0.28 (https://blood-lang.org) and Clang. The engine works without
  this step; see crates/cairn-blood/README.md. Close running engine programs first,
  because Windows locks a loaded DLL.
.EXAMPLE
  scripts\build-blood.ps1
  scripts\build-blood.ps1 -Destination dist\my-build
#>
[CmdletBinding()]
param(
    # Folders that receive the DLL. Defaults to target\debug and target\release.
    [string[]]$Destination
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if (!(Get-Command blood -ErrorAction SilentlyContinue)) {
    throw 'Blood is not on PATH. Install it from https://blood-lang.org or skip this optional step.'
}
if (!$Destination) { $Destination = 'debug', 'release' | ForEach-Object { Join-Path $repo "target\$_" } }
$Destination = $Destination | ForEach-Object { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($_) }
$stage = Join-Path $repo 'target\blood'
New-Item -ItemType Directory -Force -Path $stage | Out-Null
$library = Join-Path $stage 'cairn_blood.dll'
Push-Location (Join-Path $repo 'crates\cairn-blood\blood')
try {
    & blood build cairn_blood --emit cdylib --release --opt 3 -o $library
    if ($LASTEXITCODE -ne 0) { throw "blood build failed (code $LASTEXITCODE)." }
} finally { Pop-Location }
foreach ($folder in $Destination) {
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    Copy-Item -LiteralPath $library -Destination $folder -Force
    Write-Host "Installed $(Join-Path $folder 'cairn_blood.dll')"
}
