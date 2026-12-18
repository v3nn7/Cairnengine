# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

<#
.SYNOPSIS
    Configures the project-local Antigravity AFK lifecycle hook in .agents/hooks.json.

.DESCRIPTION
    Creates or updates the Stop hook entry (default: "afk-loop") in .agents/hooks.json
    and generates the companion handler script at .agents/hooks/afk-stop.ps1.
    Unrelated named hooks already present in .agents/hooks.json are preserved.

.PARAMETER Disable
    Sets "enabled": false on the AFK hook entry without removing it.

.PARAMETER Remove
    Removes only the AFK hook entry from .agents/hooks.json and deletes the companion
    handler script and state marker if they exist.

.PARAMETER Status
    Displays the current AFK hook configuration and state without modifying files.

.PARAMETER HookName
    Top-level key name to manage in .agents/hooks.json (default: "afk-loop").

.PARAMETER TimeoutSeconds
    Hook execution timeout in seconds (default: 15).

.PARAMETER Shell
    PowerShell executable to invoke from hooks.json: "auto", "pwsh", or "powershell"
    (default: "auto").

.EXAMPLE
    .\scripts\setup-afk-hook.ps1

.EXAMPLE
    .\scripts\setup-afk-hook.ps1 -Disable

.EXAMPLE
    .\scripts\setup-afk-hook.ps1 -Status

.EXAMPLE
    .\scripts\setup-afk-hook.ps1 -Remove
#>
[CmdletBinding(DefaultParameterSetName = 'Enable')]
param(
    [Parameter(ParameterSetName = 'Disable')]
    [switch]$Disable,

    [Parameter(ParameterSetName = 'Remove')]
    [switch]$Remove,

    [Parameter(ParameterSetName = 'Status')]
    [switch]$Status,

    [string]$HookName = 'afk-loop',

    [ValidateRange(5, 120)]
    [int]$TimeoutSeconds = 15,

    [ValidateSet('auto', 'pwsh', 'powershell')]
    [string]$Shell = 'auto'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$AgentsDir = Join-Path $RepoRoot '.agents'
$HooksDir = Join-Path $AgentsDir 'hooks'
$HooksJsonPath = Join-Path $AgentsDir 'hooks.json'
$HandlerPath = Join-Path $HooksDir 'afk-stop.ps1'
$StateFilePath = Join-Path $AgentsDir 'afk.enabled'

function Read-HooksConfig {
    param([string]$Path)

    if (-not (Test-Path -LiteralPath $Path)) {
        return @{}
    }

    $raw = Get-Content -LiteralPath $Path -Raw -Encoding UTF8
    if ([string]::IsNullOrWhiteSpace($raw)) {
        return @{}
    }

    $parsed = $raw | ConvertFrom-Json
    $map = @{}
    foreach ($prop in $parsed.PSObject.Properties) {
        $map[$prop.Name] = $prop.Value
    }
    return $map
}

function Write-Utf8NoBom {
    param(
        [string]$Path,
        [string]$Content
    )

    $dir = Split-Path -Parent $Path
    if (-not (Test-Path -LiteralPath $dir)) {
        New-Item -ItemType Directory -Path $dir -Force | Out-Null
    }

    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $encoding)
}

function Resolve-HookShell {
    param([string]$Requested)

    if ($Requested -ne 'auto') {
        return $Requested
    }

    if (Get-Command 'pwsh' -ErrorAction SilentlyContinue) {
        return 'pwsh'
    }

    return 'powershell'
}

if ($Status) {
    Write-Host "Repo root:    $RepoRoot"
    Write-Host "hooks.json:   $HooksJsonPath (exists: $(Test-Path -LiteralPath $HooksJsonPath))"
    Write-Host "Handler:      $HandlerPath (exists: $(Test-Path -LiteralPath $HandlerPath))"
    Write-Host "AFK active:   $(Test-Path -LiteralPath $StateFilePath)"

    if (Test-Path -LiteralPath $HooksJsonPath) {
        $hooks = Read-HooksConfig -Path $HooksJsonPath
        if ($hooks.ContainsKey($HookName)) {
            $entry = $hooks[$HookName]
            $enabled = $true
            if ($null -ne $entry.PSObject.Properties['enabled']) {
                $enabled = [bool]$entry.enabled
            }
            Write-Host "Hook '$HookName': configured (enabled: $enabled)"
        } else {
            Write-Host "Hook '$HookName': not configured"
        }
    }
    exit 0
}

if ($Remove) {
    $hooks = Read-HooksConfig -Path $HooksJsonPath
    if ($hooks.ContainsKey($HookName)) {
        $hooks.Remove($HookName)
        if ($hooks.Count -eq 0 -and (Test-Path -LiteralPath $HooksJsonPath)) {
            Remove-Item -LiteralPath $HooksJsonPath -Force
            Write-Host "Removed '$HookName' and deleted empty $HooksJsonPath"
        } else {
            $json = ($hooks | ConvertTo-Json -Depth 10) + "`n"
            Write-Utf8NoBom -Path $HooksJsonPath -Content $json
            Write-Host "Removed '$HookName' from $HooksJsonPath"
        }
    } else {
        Write-Host "Hook '$HookName' was not present in $HooksJsonPath"
    }

    if (Test-Path -LiteralPath $HandlerPath) {
        Remove-Item -LiteralPath $HandlerPath -Force
        Write-Host "Deleted $HandlerPath"
    }
    if (Test-Path -LiteralPath $StateFilePath) {
        Remove-Item -LiteralPath $StateFilePath -Force
        Write-Host "Deleted $StateFilePath"
    }
    exit 0
}

$HandlerScript = @'
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Antigravity Stop hook handler for Cairn Engine project-local /afk mode.
# Reads the Stop hook JSON payload from stdin and emits a strict JSON decision.

$ErrorActionPreference = 'Stop'

function Emit-Decision {
    param(
        [string]$Decision,
        [string]$Reason = ''
    )

    if ([string]::IsNullOrEmpty($Reason)) {
        $payload = @{ decision = $Decision }
    } else {
        $payload = @{ decision = $Decision; reason = $Reason }
    }

    [Console]::Out.Write(($payload | ConvertTo-Json -Compress))
    exit 0
}

try {
    $rawInput = [Console]::In.ReadToEnd()
    if ([string]::IsNullOrWhiteSpace($rawInput)) {
        Emit-Decision -Decision 'stop'
    }

    $inputData = $rawInput | ConvertFrom-Json
    $agentsRoot = Split-Path -Parent $PSScriptRoot
    $stateFile = Join-Path $agentsRoot 'afk.enabled'

    $terminationReason = ''
    if ($null -ne $inputData.PSObject.Properties['terminationReason']) {
        $terminationReason = [string]$inputData.terminationReason
    }

    if ($terminationReason -ne 'NO_TOOL_CALL') {
        Emit-Decision -Decision 'stop'
    }

    $lastUserInput = ''
    if ($null -ne $inputData.PSObject.Properties['lastUserInput']) {
        $lastUserInput = ([string]$inputData.lastUserInput).Trim()
    }

    if ($lastUserInput -match '^/afk\s+(stop|off)\b') {
        if (Test-Path -LiteralPath $stateFile) {
            Remove-Item -LiteralPath $stateFile -Force -ErrorAction SilentlyContinue
        }
        Emit-Decision -Decision 'stop'
    }

    if ($lastUserInput -match '^/afk\b') {
        if (-not (Test-Path -LiteralPath $stateFile)) {
            [System.IO.File]::WriteAllText($stateFile, "enabled`n")
        }
        Emit-Decision -Decision 'continue' -Reason 'AFK autonomous mode is active. Follow .agents/skills/afk/SKILL.md: orient via AFK_LOG.md, pick the next high-value slice, build and verify it, log the iteration, and continue until /afk stop.'
    }

    if (Test-Path -LiteralPath $stateFile) {
        Emit-Decision -Decision 'continue' -Reason 'AFK autonomous mode is active. Continue with the next iteration in AFK_LOG.md until /afk stop.'
    }

    Emit-Decision -Decision 'stop'
} catch {
    # Fail open on any unexpected parsing or I/O error.
    Emit-Decision -Decision 'stop'
}
'@

$hooks = Read-HooksConfig -Path $HooksJsonPath

if ($Disable) {
    if ($hooks.ContainsKey($HookName)) {
        $hooks[$HookName] | Add-Member -NotePropertyName 'enabled' -NotePropertyValue $false -Force
        $json = ($hooks | ConvertTo-Json -Depth 10) + "`n"
        Write-Utf8NoBom -Path $HooksJsonPath -Content $json
        if (Test-Path -LiteralPath $StateFilePath) {
            Remove-Item -LiteralPath $StateFilePath -Force
        }
        Write-Host "Disabled hook '$HookName' in $HooksJsonPath"
    } else {
        Write-Host "Hook '$HookName' is not configured yet. Run without -Disable to install it."
    }
    exit 0
}

$resolvedShell = Resolve-HookShell -Requested $Shell
Write-Utf8NoBom -Path $HandlerPath -Content ($HandlerScript + "`n")

$hookCommand = "$resolvedShell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"./hooks/afk-stop.ps1`""
$hooks[$HookName] = [ordered]@{
    enabled = $true
    Stop    = @(
        [ordered]@{
            type    = 'command'
            command = $hookCommand
            timeout = $TimeoutSeconds
        }
    )
}

$json = ($hooks | ConvertTo-Json -Depth 10) + "`n"
Write-Utf8NoBom -Path $HooksJsonPath -Content $json

Write-Host "Configured AFK hook '$HookName' in $HooksJsonPath"
Write-Host "Handler script: $HandlerPath"
Write-Host "Command:        $hookCommand"
Write-Host ""
Write-Host "Use /afk in Antigravity to start autonomous mode, and /afk stop to halt it."
