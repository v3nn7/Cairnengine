# Run from PowerShell with a single, already-built dependency profile. No Cargo.
param(
    [Parameter(Mandatory)][string]$Dependencies
)
$ErrorActionPreference = 'Stop'
$dependenciesPath = (Resolve-Path -LiteralPath $Dependencies).Path
$paths = @($dependenciesPath)
$paths += @(Get-ChildItem -Directory -Path "$dependenciesPath\*\*\out" -ErrorAction SilentlyContinue |
    ForEach-Object { $_.FullName })
$flags = @()
foreach ($path in $paths) {
    $flags += @('-L', "dependency=$path")
}
foreach ($name in 'glam', 'serde', 'serde_json') {
    $libraries = @(foreach ($path in $paths) {
        Get-ChildItem -File -LiteralPath $path -Filter "lib$name-*.rlib"
    })
    if ($libraries.Count -ne 1) { throw "Expected one cached $name rlib, found $($libraries.Count)" }
    $flags += @('--extern', "$name=$($libraries[0].FullName)")
}

$work = New-Item -ItemType Directory -Path (Join-Path $PSScriptRoot ".test-$PID")
$test = Join-Path $work.FullName 'debugger.exe'
$oldTmp, $oldTemp = $env:TMP, $env:TEMP
try {
    $env:TMP = $env:TEMP = $work.FullName
    rustc --edition=2024 --test -Dwarnings -C debuginfo=0 "$PSScriptRoot\isolated.rs" @flags -o $test
    if ($LASTEXITCODE -ne 0) { throw 'Compiling the isolated tests failed' }
    & $test 'next_58_script_debugger::' --test-threads=1 --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'The isolated tests failed' }
} finally {
    $env:TMP, $env:TEMP = $oldTmp, $oldTemp
    foreach ($artifact in 'debugger.exe', 'debugger.pdb') {
        $file = Join-Path $work.FullName $artifact
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }
    if (!(Get-ChildItem -LiteralPath $work.FullName -Force)) { Remove-Item -LiteralPath $work.FullName }
}
