<# Smoke test dedicated output and two real loopback clients; no renderer or installed state. #>
$ErrorActionPreference='Stop'
$root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work=Join-Path $root ('target\server-proof-'+[guid]::NewGuid().ToString('N'))
$project=Join-Path $work 'project'
$sample=Join-Path $root 'examples\salt-upland'
$release=Join-Path $root 'target\release'
New-Item -ItemType Directory -Path $work|Out-Null
Copy-Item -LiteralPath $sample -Destination $project -Recurse
& (Join-Path $release 'cairn.exe') build $project windows-server-release
if($LASTEXITCODE -ne 0){throw 'Dedicated export failed'}
$built=Get-ChildItem -LiteralPath (Join-Path $project 'export') -Directory |Select-Object -First 1
$manifest=Get-Content -LiteralPath (Join-Path $built.FullName 'build-manifest.json') -Raw|ConvertFrom-Json
if($manifest.kind -ne 'dedicated_server' -or $manifest.launcher -ne 'Server.cmd'){throw 'Not a dedicated build'}
if(Test-Path -LiteralPath (Join-Path $built.FullName 'cairn_render.dll')){throw 'Dedicated package includes renderer DLL'}
$serverExe=Join-Path $built.FullName 'cairn-server.exe'
$player=Join-Path $release 'cairn-app.exe'
$sout=Join-Path $work 'server.stdout';$serr=Join-Path $work 'server.stderr'
$aout=Join-Path $work 'a.stdout';$aerr=Join-Path $work 'a.stderr'
$bout=Join-Path $work 'b.stdout';$berr=Join-Path $work 'b.stderr'
$s=$null;$a=$null;$b=$null;$oldPath=$env:Path
try{
    $env:Path="$env:SystemRoot\System32;$env:SystemRoot"
    $s=Start-Process -FilePath $serverExe -WorkingDirectory (Join-Path $built.FullName 'Game') -ArgumentList '--project . --port 0 --session smoke --ticks 480' -PassThru -WindowStyle Hidden -RedirectStandardOutput $sout -RedirectStandardError $serr
    $port=0
    for($i=0;$i -lt 100;$i++){
        Start-Sleep -Milliseconds 50
        $log=Get-Content -LiteralPath $sout -Raw -ErrorAction SilentlyContinue
        if($log -match 'Cairn dedicated 127\.0\.0\.1:(\d+)'){$port=[int]$Matches[1];break}
        if($s.HasExited){throw "Server exited: $(Get-Content -LiteralPath $serr -Raw)"}
    }
    if(!$port){throw 'Server did not publish loopback address'}
    $a=Start-Process -FilePath $player -ArgumentList "--join --port $port --session smoke --ticks 150 --move east" -PassThru -WindowStyle Hidden -RedirectStandardOutput $aout -RedirectStandardError $aerr
    $b=Start-Process -FilePath $player -ArgumentList "--join --port $port --session smoke --ticks 90 --move north" -PassThru -WindowStyle Hidden -RedirectStandardOutput $bout -RedirectStandardError $berr
    if(!$a.WaitForExit(10000) -or $a.ExitCode -ne 0){throw "Client A failed: $(Get-Content -LiteralPath $aerr -Raw)"}
    if(!$b.WaitForExit(10000) -or $b.ExitCode -ne 0){throw "Client B failed: $(Get-Content -LiteralPath $berr -Raw)"}
    $ar=Get-Content -LiteralPath $aout -Raw|ConvertFrom-Json
    $br=Get-Content -LiteralPath $bout -Raw|ConvertFrom-Json
    if($ar.id -eq $br.id -or $br.actors -lt 2){throw 'Missing second independent client'}
    $ax=(((($ar.id-1)%64)%8)-3.5)*2
    $bz=[math]::Floor((($br.id-1)%64)/8)*2
    if(($ar.position[0]-$ax) -lt 0.5 -or ($bz-$br.position[2]) -lt 0.5){throw 'Authoritative movement not observed'}
    if(!$s.WaitForExit(12000) -or $s.ExitCode -ne 0){throw "Bounded server run failed: $(Get-Content -LiteralPath $serr -Raw)"}
    Write-Output "Two clients: $($ar|ConvertTo-Json -Compress) / $($br|ConvertTo-Json -Compress)"
    Write-Output "Dedicated proof: $work"
}finally{
    foreach($proc in @($a,$b,$s)){if($proc -and !$proc.HasExited){$proc.Kill();$proc.WaitForExit()}}
    $env:Path=$oldPath
}
