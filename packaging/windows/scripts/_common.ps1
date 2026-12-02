# Shared helpers, dot-sourced by setup/start/stop/status. ASCII only. Works on Windows PowerShell 5.1 and PowerShell 7.
$ErrorActionPreference = 'Stop'
$script:Root    = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$script:DataDir = Join-Path $Root 'data'
$script:LogDir  = Join-Path $DataDir 'logs'
$script:EnvFile = Join-Path $Root '.env'
$script:VenvPy  = Join-Path $Root '.venv\Scripts\python.exe'
$script:Bin     = Join-Path $Root 'bin'
$script:Procs   = @(
    @{ Name = 'janus'; Label = 'JANUS vault (Rust)';      Exe = (Join-Path $Bin 'janus-vault.exe'); Port = 57052 },
    @{ Name = 'hermes'; Label = 'IMPER/HERMES gateway (Go)'; Exe = (Join-Path $Bin 'hermes.exe');    Port = 57051 },
    @{ Name = 'bot';   Label = 'JANA brain + Telegram bot (Python)'; Exe = $VenvPy;                  Port = 0 }
)
# Fixed local addresses. Everything binds to the loopback interface only.
$script:Loopback = @{
    JANUS  = '127.0.0.1:57052'
    HERMES = '127.0.0.1:57051'
    PRICES = '127.0.0.1:57053'
    PAYEE  = '127.0.0.1:58410'
}

function Read-DotEnv([string]$Path) {
    # Returns a hashtable of KEY=VALUE from the .env file (BOM / quotes / comments tolerated). Never prints values.
    $h = @{}
    if (-not (Test-Path $Path)) { return $h }
    foreach ($line in (Get-Content -Path $Path -Encoding UTF8)) {
        $l = $line.Trim()
        if ($l -eq '' -or $l.StartsWith('#') -or -not $l.Contains('=')) { continue }
        $i = $l.IndexOf('=')
        $k = $l.Substring(0, $i).Trim()
        if ($k.StartsWith('export ')) { $k = $k.Substring(7).Trim() }
        $v = $l.Substring($i + 1).Trim().Trim('"').Trim("'")
        $h[$k] = $v
    }
    return $h
}

function Get-PidFile([string]$Name) { Join-Path $DataDir ("$Name.pid") }

function Get-RunningPid([string]$Name, [string]$ExpectedExe) {
    # A PID counts as ours only if the process still exists AND runs an executable from this folder.
    $pf = Get-PidFile $Name
    if (-not (Test-Path $pf)) { return $null }
    $txt = (Get-Content $pf -ErrorAction SilentlyContinue | Select-Object -First 1)
    $procId = 0
    if (-not [int]::TryParse("$txt".Trim(), [ref]$procId)) { return $null }
    $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
    if (-not $p) { return $null }
    try { $path = $p.Path } catch { $path = $null }
    if ($path -and ($path -like ($Root + '*'))) { return $procId }
    return $null
}

function Test-PortOpen([int]$Port) {
    $c = New-Object System.Net.Sockets.TcpClient
    try {
        $iar = $c.BeginConnect('127.0.0.1', $Port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne(500) -and $c.Connected) { return $true }
        return $false
    } catch { return $false } finally { $c.Close() }
}

function Wait-Port([int]$Port, [int]$Seconds) {
    $end = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $end) { if (Test-PortOpen $Port) { return $true }; Start-Sleep -Milliseconds 400 }
    return $false
}

function Find-Python {
    # Prefer the py launcher, then python on PATH. Needs 3.11+.
    $cands = @(
        @{ Cmd = 'py'; Args = @('-3.13') }, @{ Cmd = 'py'; Args = @('-3.12') }, @{ Cmd = 'py'; Args = @('-3.11') },
        @{ Cmd = 'py'; Args = @('-3') }, @{ Cmd = 'python'; Args = @() }, @{ Cmd = 'python3'; Args = @() }
    )
    foreach ($c in $cands) {
        if (-not (Get-Command $c.Cmd -ErrorAction SilentlyContinue)) { continue }
        try {
            $out = & $c.Cmd @($c.Args) -c "import sys; print('%d.%d' % sys.version_info[:2]); print(sys.executable)" 2>$null
            if ($LASTEXITCODE -ne 0 -or -not $out) { continue }
            $lines = @($out)
            $ver = [version]($lines[0])
            if ($ver -ge [version]'3.11') { return @{ Cmd = $c.Cmd; Args = $c.Args; Version = $lines[0]; Exe = $lines[1] } }
        } catch { continue }
    }
    return $null
}
