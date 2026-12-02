# Stops the bot, HERMES and JANUS (only processes this folder started).
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts\_common.ps1')
Set-Location $Root
$any = $false
foreach ($n in @('bot', 'hermes', 'janus')) {
    $p = $Procs | Where-Object { $_.Name -eq $n }
    $procId = Get-RunningPid $n $p.Exe
    if ($procId) {
        & taskkill.exe /PID $procId /T /F | Out-Null     # /T also ends the child python the venv launcher starts
        Write-Host "stopped $($p.Label) (pid $procId)"
        $any = $true
    }
    Remove-Item (Get-PidFile $n) -ErrorAction SilentlyContinue
}
if (-not $any) { Write-Host "Nothing was running." } else { Write-Host "All stopped. It is now safe to start the copy elsewhere." }
