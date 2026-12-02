# Shows what is running. Add -Check to also ask Telegram who the bot is (getMe) - needs the token in .env.
param([switch]$Check)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts\_common.ps1')
Set-Location $Root
foreach ($p in $Procs) {
    $procId = Get-RunningPid $p.Name $p.Exe
    $state = if ($procId) { "running (pid $procId)" } else { 'stopped' }
    $port = ''
    if ($p.Port -gt 0) { $port = if (Test-PortOpen $p.Port) { ", port $($p.Port) open" } else { ', port closed' } }
    "{0,-36} {1}{2}" -f $p.Label, $state, $port
}
"Price feed (HERMES)                  " + $(if (Test-PortOpen 57053) { 'port 57053 open' } else { 'port closed' })
"Settlement: OFF (forced by start.ps1). All services bind to 127.0.0.1 only."
$botErr = Join-Path $LogDir 'bot.err.log'
if (Test-Path $botErr) {
    $tail = Get-Content $botErr -Tail 60 -ErrorAction SilentlyContinue
    if ($tail -match 'Conflict') { Write-Host "WARNING: Telegram reports a Conflict - another copy of the bot is polling. Stop the other copy (e.g. the Grok Bot box)." -ForegroundColor Red }
    Write-Host "Last bot log lines (data\logs\bot.err.log):"
    $tail | Select-Object -Last 5 | ForEach-Object { "  $_" }
}
if ($Check) {
    if (-not (Test-Path $VenvPy)) { Write-Host 'Run setup.ps1 first.' -ForegroundColor Red; exit 1 }
    $env:JANA_BOT_ENV_FILE = $EnvFile; $env:PYTHONPATH = Join-Path $Root 'jana-brain\src'; $env:PYTHONUTF8 = '1'
    Push-Location (Join-Path $Root 'jana-brain\src')
    try { & $VenvPy -m telegram_bot --check } finally { Pop-Location }
}
