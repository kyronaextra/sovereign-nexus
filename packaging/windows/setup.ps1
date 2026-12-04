# One-time setup: checks Python 3.11+, makes a private virtual environment (.venv), installs the Python packages.
# Run:  powershell -ExecutionPolicy Bypass -File .\setup.ps1      (or double-click setup.cmd)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts\_common.ps1')
Set-Location $Root

Write-Host "== JANA / Sovereign Nexus setup ==" -ForegroundColor Cyan

# 0. Files that came from a downloaded zip carry a 'blocked' flag. Clear it (harmless if not set).
Get-ChildItem -Path $Root -Recurse -Include *.exe,*.ps1,*.cmd -ErrorAction SilentlyContinue | ForEach-Object {
    try { Unblock-File -Path $_.FullName -ErrorAction SilentlyContinue } catch { }
}

# 1. Python 3.11+
$py = Find-Python
if (-not $py) {
    Write-Host "Python 3.11 or newer was not found." -ForegroundColor Red
    Write-Host "Install it from https://www.python.org/downloads/windows/ (tick 'Add python.exe to PATH'), then run setup again."
    exit 1
}
Write-Host ("Python {0} found: {1}" -f $py.Version, $py.Exe)
if ([version]$py.Version -ge [version]'3.14') {
    Write-Host "Note: Python $($py.Version) is very new; if a package fails to install, use Python 3.12 or 3.13." -ForegroundColor Yellow
}

# 2. Binaries present?
foreach ($b in @('hermes.exe', 'janus-vault.exe')) {
    if (-not (Test-Path (Join-Path $Bin $b))) { Write-Host "Missing bin\$b - the zip looks incomplete. Unzip it again." -ForegroundColor Red; exit 1 }
}
Write-Host "Binaries: hermes.exe, janus-vault.exe found."

# 3. venv
if (-not (Test-Path $VenvPy)) {
    Write-Host "Creating virtual environment in .venv ..."
    & $py.Cmd @($py.Args) -m venv (Join-Path $Root '.venv')
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $VenvPy)) { Write-Host "Could not create the virtual environment." -ForegroundColor Red; exit 1 }
} else {
    Write-Host ".venv already exists (reusing it)."
}

# 4. packages
Write-Host "Installing Python packages (needs internet, takes a minute) ..."
& $VenvPy -m pip install --disable-pip-version-check --upgrade pip | Out-Null
& $VenvPy -m pip install --disable-pip-version-check --require-hashes -r (Join-Path $Root 'requirements-windows.txt')
if ($LASTEXITCODE -ne 0) { Write-Host "pip install failed. Check your internet connection and try again." -ForegroundColor Red; exit 1 }

# 5. import check (does not need any key)
$env:PYTHONPATH = (Join-Path $Root 'jana-brain\src')
$env:PYTHONUTF8 = '1'
& $VenvPy -c "import telegram_bot.core, telegram_bot.gateway, grpc, telegram; print('Python side OK')"
if ($LASTEXITCODE -ne 0) { Write-Host "The Python code did not import. Re-run setup; if it still fails, send me the message above (it contains no secrets)." -ForegroundColor Red; exit 1 }

# 6. folders + .env reminder
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
if (-not (Test-Path $EnvFile)) {
    Write-Host ""
    Write-Host "Next: copy .env.example to .env and fill in TELEGRAM_BOT_TOKEN and VENICE_API_KEY (in Notepad), then run start.ps1." -ForegroundColor Yellow
} else {
    Write-Host ".env found. Next: run start.ps1."
}
Write-Host "Setup finished." -ForegroundColor Green
