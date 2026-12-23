# PowerShell 7, from any directory. Uses existing MSVC debug artifacts only.
param([switch]$Gpu)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../../../..").Path
$cache = "$root/target/debug"
$build = "$PSScriptRoot/.check-$PID"
$oldTemp, $oldTmp, $oldThreads = $env:TEMP, $env:TMP, $env:RAYON_NUM_THREADS
New-Item -ItemType Directory -Path $build | Out-Null
try {
    $env:TEMP = $build
    $env:TMP = $build
    $env:RAYON_NUM_THREADS = '1'
    # Accept both Cargo cache layouts. Include proc-macro directories too.
    $paths = @("$cache/deps", "$cache/build") | Where-Object { Test-Path -LiteralPath $_ }
    if (!$paths) { throw "No debug cache in $cache" }
    $libs = @(Get-ChildItem -LiteralPath $paths -File -Recurse -Filter '*.rlib')
    $macros = @(Get-ChildItem -LiteralPath $paths -File -Recurse -Filter '*.dll')
    $options = @(($libs + $macros) | ForEach-Object { "-Ldependency=$($_.DirectoryName)" } | Sort-Object -Unique)
    foreach ($dep in 'naga', 'pollster', 'wgpu') {
        $lib = $libs | Where-Object { $_.Name -like "lib$dep-*.rlib" } |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (!$lib) { throw "Missing cached $dep rlib under $cache" }
        $options += "--extern=$dep=$($lib.FullName)"
    }
    Set-Content -LiteralPath "$build/deps.rsp" -Value $options -Encoding utf8NoBOM
    rustc --edition=2024 --test "$PSScriptRoot/check.rs" -C codegen-units=1 -C debuginfo=0 "@$build/deps.rsp" -o "$build/check.exe"
    if ($LASTEXITCODE -ne 0) { throw "rustc failed. Check the toolchain and cached dependencies." }
    $flags = @('--test-threads=1', '--nocapture')
    if ($Gpu) { $flags += '--include-ignored' }
    & "$build/check.exe" @flags
    if ($LASTEXITCODE -ne 0) { throw "Natural material checks failed" }
} finally {
    $env:TEMP, $env:TMP, $env:RAYON_NUM_THREADS = $oldTemp, $oldTmp, $oldThreads
    foreach ($file in 'check.exe', 'check.pdb', 'deps.rsp') {
        if (Test-Path -LiteralPath "$build/$file") { Remove-Item -LiteralPath "$build/$file" }
    }
    if (!(Get-ChildItem -LiteralPath $build -Force)) { Remove-Item -LiteralPath $build }
}
