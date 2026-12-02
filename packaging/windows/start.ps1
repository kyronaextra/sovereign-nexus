# Starts JANUS (vault), IMPER/HERMES (gateway) and the JANA Telegram bot, hidden, bound to 127.0.0.1 only.
# Settlement is forced OFF. Run:  powershell -ExecutionPolicy Bypass -File .\start.ps1
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts\_common.ps1')
Set-Location $Root

function Fail([string]$m) { Write-Host $m -ForegroundColor Red; exit 1 }
function FailStop([string]$m) {
    # A failure after something was launched: tidy up so nothing half-started keeps running.
    Write-Host $m -ForegroundColor Red
    & (Join-Path $PSScriptRoot 'stop.ps1') | Out-Null
    exit 1
}

# --- preflight ---------------------------------------------------------------
if (-not (Test-Path $VenvPy)) { Fail "No .venv yet. Run setup.ps1 first." }
if (-not (Test-Path $EnvFile)) { Fail "No .env file. Copy .env.example to .env and fill in TELEGRAM_BOT_TOKEN and VENICE_API_KEY." }
$cfg = Read-DotEnv $EnvFile

# Refuse private keys: this package never holds a signing key.
foreach ($k in $cfg.Keys) {
    if (($k -match 'PRIVATE_KEY|SEED|MNEMONIC|RECOVERY' -and $cfg[$k] -ne '') -or $cfg[$k] -match '^(0x)?[0-9a-fA-F]{64}$') {
        Fail "Your .env contains '$k'. This package must not hold a private key. Remove that line and start again."
    }
}
if ($cfg['JANUS_SETTLEMENT_ENABLED'] -and $cfg['JANUS_SETTLEMENT_ENABLED'].ToLower() -notin @('false', '0', 'no', 'off')) {
    Write-Host "Note: .env says JANUS_SETTLEMENT_ENABLED=$($cfg['JANUS_SETTLEMENT_ENABLED']) - ignored. This package forces settlement OFF." -ForegroundColor Yellow
}
# Token may come from .env or from a Windows environment variable.
$token = $cfg['TELEGRAM_BOT_TOKEN']; if (-not $token) { $token = $env:TELEGRAM_BOT_TOKEN }
if (-not $token -or $token -notmatch '^\d{6,}:[A-Za-z0-9_-]{30,}$') {
    Fail "TELEGRAM_BOT_TOKEN in .env is empty or does not look like a BotFather token (1234567890:AAH...)."
}
$venice = $cfg['VENICE_API_KEY']; if (-not $venice) { $venice = $env:VENICE_API_KEY }
if (-not $venice) { Write-Host "Note: VENICE_API_KEY is empty - plain-text chat will be OFF (commands still work)." -ForegroundColor Yellow }
if (-not $cfg['JANA_OWNER_TELEGRAM_ID']) { Write-Host "Note: JANA_OWNER_TELEGRAM_ID is empty - the bot will refuse everyone." -ForegroundColor Yellow }
$rpc = $cfg['ARB_SEPOLIA_RPC_URL']
foreach ($p in $Procs) {
    if (-not (Test-Path $p.Exe)) { Fail "Missing $($p.Exe). Run setup.ps1 (or unzip again)." }
    $running = Get-RunningPid $p.Name $p.Exe
    if ($running) { Fail "$($p.Label) is already running (pid $running). Run stop.ps1 first." }
}
foreach ($pt in @(57052, 57051, 57053, 58410)) {
    if (Test-PortOpen $pt) { Fail "Port $pt on 127.0.0.1 is already in use by another program. Stop it (or run stop.ps1) and try again." }
}

Write-Host ""
Write-Host "IMPORTANT: only ONE copy of @JANAX402_bot may poll Telegram at a time." -ForegroundColor Yellow
Write-Host "If the copy on the Grok Bot box is still running, the two will fight (Telegram error 409 Conflict)."
Write-Host ""

New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

# --- environment helpers -----------------------------------------------------
$secretNames = @('TELEGRAM_BOT_TOKEN', 'VENICE_API_KEY', 'JANUS_SIGNER_PRIVATE_KEY', 'ARB_SEPOLIA_RPC_URL')
$saved = @{}
foreach ($n in $secretNames) { $saved[$n] = [Environment]::GetEnvironmentVariable($n, 'Process') }

function Clear-Secrets { foreach ($n in $secretNames) { [Environment]::SetEnvironmentVariable($n, $null, 'Process') } }

function Launch([string]$Name, [string]$Exe, [string[]]$ArgList, [string]$WorkDir) {
    $out = Join-Path $LogDir "$Name.out.log"; $err = Join-Path $LogDir "$Name.err.log"
    $sp = @{ FilePath = $Exe; WorkingDirectory = $WorkDir; WindowStyle = 'Hidden'; PassThru = $true
             RedirectStandardOutput = $out; RedirectStandardError = $err }
    if ($ArgList -and $ArgList.Count -gt 0) { $sp['ArgumentList'] = $ArgList }
    $proc = Start-Process @sp
    Set-Content -Path (Get-PidFile $Name) -Value $proc.Id -Encoding ASCII
    return $proc
}

try {
    # Common, non-secret settings for every process. Settlement is OFF, loopback only.
    $env:JANUS_SETTLEMENT_ENABLED  = 'false'
    $env:JANUS_CONFIG              = Join-Path $Root 'config\janus.toml'
    $env:JANUS_DB_PATH             = Join-Path $DataDir 'janus-ledger.sqlite'
    $env:JANUS_LISTEN_ADDR         = $Loopback.JANUS
    $env:HERMES_LISTEN_ADDR        = $Loopback.HERMES
    $env:HERMES_PRICES_ADDR        = $Loopback.PRICES
    $env:JANUS_ADDR                = $Loopback.JANUS
    $env:IMPER_ADDR                = $Loopback.HERMES
    $env:HERMES_PRICES_URL         = 'http://' + $Loopback.PRICES
    $env:RUST_LOG                  = 'info'
    $env:PYTHONUTF8                = '1'
    Remove-Item Env:\JANUS_ALLOW_INSECURE_LISTEN -ErrorAction SilentlyContinue

    # 1. JANUS gets ONLY the read-only RPC URL (no signer key, no bot token, no Venice key).
    Clear-Secrets
    if ($rpc) { $env:ARB_SEPOLIA_RPC_URL = $rpc }
    Write-Host "Starting JANUS vault (settlement OFF) ..."
    $null = Launch 'janus' (Join-Path $Bin 'janus-vault.exe') @('serve') $Root
    if (-not (Wait-Port 57052 25)) { FailStop "JANUS did not come up. See data\logs\janus.err.log" }

    # 2. HERMES gets no secrets at all.
    Clear-Secrets
    Write-Host "Starting IMPER/HERMES gateway + read-only price feed ..."
    $null = Launch 'hermes' (Join-Path $Bin 'hermes.exe') @('-config', ('"' + (Join-Path $Root 'config\hermes.json') + '"')) $Root
    if (-not (Wait-Port 57051 25)) { FailStop "HERMES did not come up. See data\logs\hermes.err.log" }

    # 3. The bot reads its secrets from .env itself (allowlisted keys only). Pass the safe JANA_BOT_* settings.
    Clear-Secrets
    if ($saved['TELEGRAM_BOT_TOKEN']) { $env:TELEGRAM_BOT_TOKEN = $saved['TELEGRAM_BOT_TOKEN'] }
    if ($saved['VENICE_API_KEY'])     { $env:VENICE_API_KEY     = $saved['VENICE_API_KEY'] }
    $env:JANA_BOT_ENV_FILE   = $EnvFile
    $env:JANA_BOT_STATE_DIR  = $DataDir
    $env:JANA_BOT_JANUS_BIN  = Join-Path $Bin 'janus-vault.exe'
    $env:PYTHONPATH          = Join-Path $Root 'jana-brain\src'
    foreach ($k in $cfg.Keys) { if ($k -like 'JANA_BOT_*' -and $k -notin @('JANA_BOT_ENV_FILE', 'JANA_BOT_STATE_DIR', 'JANA_BOT_JANUS_BIN') -and $cfg[$k]) { [Environment]::SetEnvironmentVariable($k, $cfg[$k], 'Process') } }
    Write-Host "Starting JANA Telegram bot ..."
    $null = Launch 'bot' $VenvPy @('-m', 'telegram_bot') (Join-Path $Root 'jana-brain\src')
    Start-Sleep -Seconds 4
    if (-not (Get-RunningPid 'bot' $VenvPy)) { FailStop "The bot exited right away. See data\logs\bot.err.log" }
}
finally {
    Clear-Secrets
    foreach ($n in $secretNames) { if ($saved[$n]) { [Environment]::SetEnvironmentVariable($n, $saved[$n], 'Process') } }
}

Write-Host ""
Write-Host "JANA is running. Settlement: OFF (forced). Listening on 127.0.0.1 only." -ForegroundColor Green
Write-Host "Check it with status.ps1, stop it with stop.ps1. Logs: data\logs\"
Write-Host "Now message @JANAX402_bot on Telegram: /status"
