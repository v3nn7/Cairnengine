# Isolated Windows check. Reads prebuilt dependencies; never invokes Cargo.
param([string]$Dependencies = "$PSScriptRoot/../../../../target/gameplay-script-integration/debug/build")

$ErrorActionPreference = 'Stop'
$deps = (Resolve-Path -LiteralPath $Dependencies).Path
$libs = Get-ChildItem -Path $deps -Recurse -File -Include '*.rlib','serde_derive-*.dll'
$flags = @('--edition=2024', '-Cdebuginfo=0')
foreach ($directory in ($libs.DirectoryName | Sort-Object -Unique)) {
    $flags += @('-L', "dependency=$directory")
}
foreach ($name in @('glam', 'serde', 'serde_json')) {
    $matchesForCrate = @($libs | Where-Object { $_.Name -like "lib$name-*.rlib" })
    if ($matchesForCrate.Count -ne 1) { throw "Expected one cached $name rlib in $deps. Pass a matching -Dependencies directory." }
    $flags += @('--extern', "$name=$($matchesForCrate[0].FullName)")
}

function Invoke-IsolatedRustc {
    & rustc @args
    if ($LASTEXITCODE -ne 0) { throw "rustc exited with $LASTEXITCODE" }
}

$work = Join-Path $PSScriptRoot ('.check-' + [guid]::NewGuid().ToString('N'))
$oldTemp, $oldTmp = $env:TEMP, $env:TMP
New-Item -ItemType Directory -Path $work -ErrorAction Stop | Out-Null
try {
    $env:TEMP = $env:TMP = $work
    $sdk = Join-Path $work 'libcairn_sdk.rlib'
    $exe = Join-Path $work 'reload_tests.exe'
    Invoke-IsolatedRustc @flags --test "$PSScriptRoot/isolated.rs" -o $exe
    Invoke-IsolatedRustc --edition=2024 --crate-name cairn_sdk --crate-type rlib "$PSScriptRoot/../../../cairn-sdk/src/lib.rs" -o $sdk
    $fixture = @('--edition=2024', '--crate-type', 'cdylib', '--extern', "cairn_sdk=$sdk", "$PSScriptRoot/fixture.rs")
    Invoke-IsolatedRustc @fixture -o "$work/v1.dll"
    Invoke-IsolatedRustc @fixture --cfg v2 -o "$work/v2.dll"
    & $exe next_57_ --test-threads=1 --nocapture
    if ($LASTEXITCODE -ne 0) { throw "Isolated tests exited with $LASTEXITCODE" }
} finally {
    $env:TEMP, $env:TMP = $oldTemp, $oldTmp
    # Only the files in this run's freshly created output directory.
    if ((Split-Path -Parent $work) -eq $PSScriptRoot -and (Split-Path -Leaf $work) -match '^\.check-[0-9a-f]{32}$') {
        Get-ChildItem -LiteralPath $work -File -Force | ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force }
        Remove-Item -LiteralPath $work -ErrorAction Stop
    }
}
