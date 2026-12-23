# PowerShell 7. Use only libraries already compiled by this checkout.
param([switch]$Gpu, [switch]$Typecheck)
$ErrorActionPreference = 'Stop'
$cache = (Resolve-Path -LiteralPath "$PSScriptRoot/../../../../target/debug").Path
$paths = @("$cache/deps", "$cache/build") | Where-Object { Test-Path -LiteralPath $_ }
if (!$paths) { throw 'Missing prebuilt debug dependencies' }

$libs = @(Get-ChildItem -LiteralPath $paths -File -Recurse -Filter '*.rlib')
$macros = @(Get-ChildItem -LiteralPath $paths -File -Recurse -Filter '*.dll')
$flags = @(($libs + $macros) | ForEach-Object { "-Ldependency=$($_.DirectoryName)" } | Sort-Object -Unique)
foreach ($name in 'anyhow','bytemuck','glam','naga','pollster','serde','serde_json','wgpu') {
    $lib = $libs | Where-Object { $_.Name -like "lib$name-*.rlib" } |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (!$lib) { throw "No cached $name library" }
    $flags += "--extern=$name=$($lib.FullName)"
}

$work = "$PSScriptRoot/.check-$PID"
$oldTemp, $oldTmp = $env:TEMP, $env:TMP
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $env:TEMP = $work
    $env:TMP = $work
    Set-Content -LiteralPath "$work/deps.rsp" -Value $flags -Encoding utf8NoBOM
    $argsRust = @('--edition=2024', '--test', "$PSScriptRoot/check.rs", '-Ccodegen-units=1',
                  '-Cdebuginfo=0', "@$work/deps.rsp")
    if ($Typecheck) { $argsRust += @('--emit=metadata', '-o', "$work/check.rmeta") }
    else { $argsRust += @('-o', "$work/check.exe") }
    rustc @argsRust
    if ($LASTEXITCODE) { throw 'Foliage test compilation failed' }
    if (!$Typecheck) {
        $argsTest = @('--test-threads=1', '--nocapture')
        if ($Gpu) { $argsTest += '--include-ignored' }
        & "$work/check.exe" @argsTest
        if ($LASTEXITCODE) { throw 'Foliage test failed' }
    }
} finally {
    $env:TEMP, $env:TMP = $oldTemp, $oldTmp
    foreach ($file in 'check.exe', 'check.pdb', 'check.rmeta', 'deps.rsp') {
        if (Test-Path -LiteralPath "$work/$file") { Remove-Item -LiteralPath "$work/$file" }
    }
    if (!(Get-ChildItem -LiteralPath $work -Force)) { Remove-Item -LiteralPath $work }
}
