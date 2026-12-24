<# Optional per-user PATH integration for the Windows installer. No admin, machine PATH,
   setx/truncation, PATH expansion, shell evaluation, or changes in portable installs. #>
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Add','Remove')][string]$Action,
      [Parameter(Mandatory)][string]$InstallDirectory)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
function NormalizeEntry([string]$Value){
    $Value.Trim().Trim('"').Replace('/','\').TrimEnd('\')
}
$dir=[IO.Path]::GetFullPath($InstallDirectory).TrimEnd('\')
if(!$dir -or $dir.Contains(';') -or $dir.Contains('%') -or $dir -match '[\x00-\x1f]'){throw 'This install directory cannot safely be registered in PATH.'}
$hkcu=[Microsoft.Win32.Registry]::CurrentUser
$state=$hkcu.CreateSubKey('Software\CairnEngine')
$settings=$hkcu.CreateSubKey('Environment')
$rawOption=[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames
try {
    $old=$settings.GetValue('Path',$null,$rawOption)
    $kind=if($null -eq $old){[Microsoft.Win32.RegistryValueKind]::ExpandString}else{$settings.GetValueKind('Path')}
    if($kind -notin @([Microsoft.Win32.RegistryValueKind]::String,[Microsoft.Win32.RegistryValueKind]::ExpandString)){throw 'Unsupported current-user Path registry type; left untouched.'}
    $list=New-Object 'System.Collections.Generic.List[string]'
    if(![string]::IsNullOrEmpty($old)){foreach($s in ([string]$old).Split(';')){$list.Add($s)}}
    $owned=[string]$state.GetValue('CliPathEntry','',$rawOption)
    if($Action -eq 'Add'){
        if($owned -and (NormalizeEntry $owned) -ine (NormalizeEntry $dir)){throw 'Another Cairn installation owns a PATH entry; no changes made.'}
        foreach($s in $list){if((NormalizeEntry $s) -ieq (NormalizeEntry $dir)){return}}
        $list.Add($dir)
        $next=[string]::Join(';',$list)
        if($next.Length -gt 32760){throw 'PATH too long; no changes made.'}
        $state.SetValue('CliPathEntry',$dir,[Microsoft.Win32.RegistryValueKind]::String)
        try{$settings.SetValue('Path',$next,$kind)}catch{$state.DeleteValue('CliPathEntry',$false);throw}
    }else{
        if(!$owned -or (NormalizeEntry $owned) -ine (NormalizeEntry $dir)){return}
        # Remove one exact entry only. Leave manually edited or additional entries alone.
        for($i=$list.Count-1;$i -ge 0;$i--){
            if($list[$i] -ceq $owned){
                $list.RemoveAt($i)
                if($list.Count){$settings.SetValue('Path',[string]::Join(';',$list),$kind)}
                elseif($null -ne $old){$settings.DeleteValue('Path',$false)}
                break
            }
        }
        $state.DeleteValue('CliPathEntry',$false)
    }
}finally{$settings.Dispose();$state.Dispose()}
