<# Local .NET 8 + Rust hostfxr proof. No added NuGet feeds; no external downloads. #>
$ErrorActionPreference='Stop'
$root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
    $out=Join-Path $root ('target\managed-proof-'+[guid]::NewGuid().ToString('N'))
    foreach($check in @(
        @{Project='managed/Cairn.Managed.Host'; Name='host'; Defines=''},
        @{Project='managed/Fixture'; Name='v1'; Defines=''},
        @{Project='managed/Fixture'; Name='v2'; Defines='FAST'},
        @{Project='managed/Fixture'; Name='bad'; Defines='BROKEN'}
    )){
        $args1=@('build',$check.Project,'-c','Release','--configfile','managed/NuGet.Config','--nologo','-o',(Join-Path $out $check.Name))
        if($check.Defines){$args1+="-p:DefineConstants=$($check.Defines)"}
        & dotnet @args1
        if($LASTEXITCODE -ne 0){throw "Managed fixture failed: $($check.Name)"}
    }
    $previous=$env:CAIRN_MANAGED_TEST
    try {
        $env:CAIRN_MANAGED_TEST=$out
        & cargo test --offline --locked --release -p cairn-script-core --lib managed::tests -- --include-ignored --nocapture
        if($LASTEXITCODE -ne 0){throw 'Managed host acceptance failed'}
        & cargo test --offline --locked --release -p cairn-dynamics --lib script_ -- --include-ignored --nocapture
        if($LASTEXITCODE -ne 0){throw 'Managed scene API acceptance failed'}
    }finally{$env:CAIRN_MANAGED_TEST=$previous}
    Write-Output "Managed proof: $out"
}finally{Pop-Location}
