# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Runs inside the Windows VM (started by scripts/platforms/windows.sh run): unpacks the working copy,
# runs the same fast checks and browser suites as on the Mac, and builds the NSIS installer.
$ErrorActionPreference = 'Stop'
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
$bash = 'C:\Program Files\Git\bin\bash.exe'
function Invoke-Checked { param([scriptblock]$Block, [string]$What)
  & $Block; if ($LASTEXITCODE -ne 0) { throw "$What failed ($LASTEXITCODE)" } }

$src = 'C:\can\src'
if (Test-Path $src) { Remove-Item -Recurse -Force $src }
New-Item -ItemType Directory $src | Out-Null
Invoke-Checked { tar -xf C:\can\src.tar -C $src } 'unpacking'
Set-Location $src
# a throwaway repository, so the scripts can identify exactly what was tested
Invoke-Checked { git init -q; git config core.autocrlf false; git add -A; git -c user.name=t -c user.email=t@localhost -c commit.gpgsign=false commit -qm snapshot } 'snapshot'

$venv = 'C:\can\venv'
if (-not (Test-Path "$venv\Scripts\python.exe")) {
  Invoke-Checked { python -m venv $venv } 'venv'
  Invoke-Checked { & "$venv\Scripts\pip" install --require-hashes --no-deps -r tests\requirements.txt } 'Playwright'
  Invoke-Checked { & "$venv\Scripts\python" -m playwright install chromium } 'Chromium'
}
$env:PYTHON = "$venv/Scripts/python.exe"
$env:CARGO_TARGET_DIR = 'C:\can\target'          # kept between runs: later builds are incremental
$env:STATUS_DIR = 'C:\can\status'
# x64 runs under emulation on ARM64 Windows (about 10x slower): timing budgets x3 there only
$env:CAN_SLOW_FACTOR = if ((Get-CimInstance Win32_Processor).Architecture -eq 12) { '3' } else { '1' }

Invoke-Checked { & $bash scripts/test.sh fast } 'fast checks'
Invoke-Checked { & $bash scripts/test.sh browser } 'browser suites'
Write-Host "`n== NSIS installer (x64)"
Push-Location app
Invoke-Checked { cargo tauri build --bundles nsis } 'installer build'
Pop-Location
if (Test-Path C:\can\out) { Remove-Item -Recurse -Force C:\can\out }
New-Item -ItemType Directory C:\can\out | Out-Null
Get-ChildItem "$env:CARGO_TARGET_DIR\release\bundle\nsis\CtrlAltNotes*-setup.exe" | Copy-Item -Destination C:\can\out\
Write-Host 'windows: all passed'
