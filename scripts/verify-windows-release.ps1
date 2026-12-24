<# Verify the actual release installer and portable archive without registering an installation.
   Run from a Developer Windows system. Temporary evidence stays under target/release-smoke/.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
      [Parameter(Mandatory)][string]$OutputDirectory)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$root=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$out=(Resolve-Path -LiteralPath $OutputDirectory).Path
$zip=Join-Path $out 'cairn-windows-x86_64.zip'
$setup=Join-Path $out "CairnEngine-Setup-$Version.exe"
$release=Join-Path $root 'target\release'
$work=Join-Path $root ('target\release-smoke\' + $Version + '-' + [guid]::NewGuid().ToString('N'))
$install=Join-Path $work 'from installer'
$expanded=Join-Path $work 'from zip'
$regInstall='HKCU:\Software\CairnEngine'
$regUninstall='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine'
function Fingerprint($path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() }
function RegValue($key,$name) {
    if (!(Test-Path -LiteralPath $key)) {return '<missing>'}
    [string](Get-ItemPropertyValue -LiteralPath $key -Name $name -ErrorAction SilentlyContinue)
}
if ((Get-Item -LiteralPath $setup).VersionInfo.ProductVersion -ne $Version) {throw 'Incorrect installer product version.'}
$prior=@((RegValue $regInstall InstallDir),(RegValue $regUninstall DisplayVersion),(RegValue 'HKCU:\Environment' Path))
New-Item -ItemType Directory -Path $work -Force|Out-Null
Expand-Archive -LiteralPath $zip -DestinationPath $expanded
# NSIS requires /D last and unquoted, even when the directory includes spaces.
$p=Start-Process -FilePath $setup -ArgumentList "/S /PORTABLE /D=$install" -WindowStyle Hidden -Wait -PassThru
if ($p.ExitCode -ne 0 -or (Test-Path -LiteralPath (Join-Path $install 'Uninstall.exe'))) {throw 'Portable-mode extraction failed.'}
$after=@((RegValue $regInstall InstallDir),(RegValue $regUninstall DisplayVersion),(RegValue 'HKCU:\Environment' Path))
if (Compare-Object $prior $after) {throw 'Portable extraction changed the install registration.'}
$zipFiles = @(Get-ChildItem -LiteralPath $expanded -Recurse -File)
$installed = @(Get-ChildItem -LiteralPath $install -Recurse -File)
if($zipFiles.Count -ne $installed.Count){throw 'ZIP/installer different file counts'}
foreach($f in $zipFiles){
    $relative=$f.FullName.Substring($expanded.Length+1)
    if((Fingerprint $f.FullName) -ne (Fingerprint (Join-Path $install $relative))){throw "ZIP/installer mismatch: $relative"}
    if($f.DirectoryName -eq $expanded -and $f.Extension -in @('.exe','.dll')){
        if((Fingerprint $f.FullName) -ne (Fingerprint (Join-Path $release $f.Name))){throw "Packaged binary differs from release build: $relative"}
    }
}
$oldPath=$env:Path; $oldProfile=$env:USERPROFILE; $oldLocal=$env:LOCALAPPDATA; $oldRoam=$env:APPDATA; $oldHome=$env:HOME
try {
    # Do not search toolchain directories for missing runtime DLLs or change existing Hub data.
    $env:Path=(Join-Path $env:WINDIR 'System32')+';'+$env:WINDIR
    $env:USERPROFILE=Join-Path $work 'profile'; $env:HOME=$env:USERPROFILE
    $env:LOCALAPPDATA=Join-Path $env:USERPROFILE 'AppData\Local'; $env:APPDATA=Join-Path $env:USERPROFILE 'AppData\Roaming'
    New-Item -ItemType Directory -Path $env:LOCALAPPDATA,$env:APPDATA -Force|Out-Null
    $cli=Join-Path $install 'cairn.exe'
    if ((& $cli --version) -ne "Cairn Engine $Version" -or $LASTEXITCODE -ne 0) {throw 'Installed Cairn CLI version mismatch.'}
    $list=(& $cli profiles (Join-Path $install 'examples\salt-upland')) -join [Environment]::NewLine
    if($LASTEXITCODE -ne 0 -or $list -notmatch 'windows-release' -or $list -notmatch 'linux-dev' -or $list -notmatch 'windows-server-release'){throw 'Installed CLI cannot list project profiles.'}
    foreach($name in 'app','editor','hub'){
        $shot=Join-Path $work "$name.png"
        $args1=if($name -eq 'hub'){@('--screenshot',$shot)}else{@('--project',(Join-Path $install 'examples\salt-upland\project.cairn'),'--screenshot',$shot)}
        # Native argument boundary preserved; working directory is the extracted package.
        $info=[Diagnostics.ProcessStartInfo]::new()
        $info.FileName=Join-Path $install "cairn-$name.exe"; $info.WorkingDirectory=$install
        $info.UseShellExecute=$false; $info.CreateNoWindow=$true; $info.WindowStyle='Hidden'
        $info.Arguments=($args1 | ForEach-Object {'"'+$_+'"'}) -join ' '
        $proc=[Diagnostics.Process]::Start($info)
        if(!$proc.WaitForExit(120000)) { $proc.Kill();throw "$name timed out." }
        if($proc.ExitCode -ne 0 -or !(Test-Path -LiteralPath $shot) -or (Get-Item -LiteralPath $shot).Length -lt 4096){throw "$name capture failed ($($proc.ExitCode))."}
    }
}finally{ $env:Path=$oldPath;$env:USERPROFILE=$oldProfile;$env:LOCALAPPDATA=$oldLocal;$env:APPDATA=$oldRoam;$env:HOME=$oldHome }
foreach($f in $setup,$zip){ Write-Output "$(Fingerprint $f)  $([IO.Path]::GetFileName($f))  $((Get-Item -LiteralPath $f).Length) bytes" }
Write-Output "Verified: $($zipFiles.Count) files, original optimized EXE/DLLs, app/editor/hub screenshots. Evidence: $work"
