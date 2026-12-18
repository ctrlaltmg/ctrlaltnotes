# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# One-time setup of the Windows 11 build VM (run inside the VM, in PowerShell as Administrator):
#
#   Set-ExecutionPolicy -Scope Process Bypass
#   .\windows-setup.ps1 -PublicKey "ssh-ed25519 AAAA... ctrlaltnotes-vm"
#
# Installs, with winget from the official sources: Git, Rust (x64, the version pinned by the
# repository installs on first use), Visual Studio 2022 Build Tools (C++ x64), Node 22 LTS (x64),
# Python 3.12 (x64) and the Tauri CLI. Enables the OpenSSH server for key login only (no
# passwords), reachable from private networks only, with PowerShell as its shell.
# On Windows 11 on ARM the x64 tools run in Windows' emulator, so builds match the x64 release.
param([Parameter(Mandatory = $true)][string]$PublicKey)
$ErrorActionPreference = 'Stop'
if ($PublicKey -notmatch '^ssh-ed25519 [A-Za-z0-9+/=]+( .*)?$') { throw 'PublicKey must be one ssh-ed25519 public key line' }

function Get-Pkg($id, $extra = @()) {
  Write-Host "== $id"
  winget install --id $id --exact --silent --accept-package-agreements --accept-source-agreements --source winget @extra
  if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne -1978335189) { throw "winget failed for $id ($LASTEXITCODE)" }  # -1978335189: already installed
}

Get-Pkg Git.Git
Get-Pkg Rustlang.Rustup @('--architecture', 'x64')
Get-Pkg Microsoft.VisualStudio.2022.BuildTools @('--override',
  '--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --add Microsoft.VisualStudio.Component.Windows11SDK.22621')
# the VS installer can report success with the C++ tools missing: check for the x64 linker
$vc = Get-ChildItem "${env:ProgramFiles(x86)}\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC" -Recurse -Filter link.exe -ErrorAction SilentlyContinue |
  Where-Object FullName -like '*\Hostx64\x64\*'
if (-not $vc) { throw 'Visual Studio C++ x64 tools are missing: open Visual Studio Installer, Modify Build Tools, tick "Desktop development with C++", then run this script again' }
Get-Pkg OpenJS.NodeJS.LTS @('--architecture', 'x64')
Get-Pkg Python.Python.3.12 @('--architecture', 'x64')

Write-Host '== OpenSSH server (key login only, private networks only)'
Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0 | Out-Null
$cfg = "$env:ProgramData\ssh\sshd_config"
Start-Service sshd; Stop-Service sshd          # first start writes the default config and host keys
$text = Get-Content $cfg -Raw
foreach ($kv in @('PasswordAuthentication no', 'PubkeyAuthentication yes', 'PermitEmptyPasswords no')) {
  $k = $kv.Split(' ')[0]
  $text = $text -replace "(?m)^#?\s*$k\s+.*$", $kv
  if ($text -notmatch "(?m)^$k ") { $text = "$kv`r`n" + $text }
}
Set-Content $cfg $text -Encoding ascii
New-ItemProperty -Path 'HKLM:\SOFTWARE\OpenSSH' -Name DefaultShell -PropertyType String -Force `
  -Value "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" | Out-Null

# the key: administrators use one shared file with strict permissions, other users their own
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')
if ($isAdmin) {
  $keys = "$env:ProgramData\ssh\administrators_authorized_keys"
  Add-Content $keys $PublicKey -Encoding ascii
  icacls $keys /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F' | Out-Null
} else {
  New-Item -ItemType Directory -Force "$HOME\.ssh" | Out-Null
  Add-Content "$HOME\.ssh\authorized_keys" $PublicKey -Encoding ascii
}
# Windows calls a VM's network "Public" (unidentified). The VM's network is private to the host Mac
# (UTM shared network), so mark it Private, and accept SSH only on Private networks and only from
# the host's subnet.
Get-NetConnectionProfile | Where-Object NetworkCategory -eq 'Public' | Set-NetConnectionProfile -NetworkCategory Private
$subnet = (Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.PrefixOrigin -eq 'Dhcp' } | Select-Object -First 1)
$remote = if ($subnet) { "$($subnet.IPAddress -replace '\.\d+$', '.0')/$($subnet.PrefixLength)" } else { 'LocalSubnet' }
Get-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -ErrorAction SilentlyContinue | Set-NetFirewallRule -Profile Private -RemoteAddress $remote
Set-Service sshd -StartupType Automatic; Start-Service sshd

Write-Host '== Tauri CLI (pinned like CI)'
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
# The release is Windows x64, built by an x64 compiler (as in CI). On an ARM64 VM rustup installs an
# ARM64 toolchain and refuses an x64 default, so the pinned x64 toolchain is chosen for this user with
# RUSTUP_TOOLCHAIN (Windows runs it under x64 emulation). Keep the version equal to rust-toolchain.toml.
$rust = '1.100.1-x86_64-pc-windows-msvc'
rustup toolchain install $rust --profile minimal -c clippy -c rustfmt --force-non-host
[Environment]::SetEnvironmentVariable('RUSTUP_TOOLCHAIN', $rust, 'User'); $env:RUSTUP_TOOLCHAIN = $rust
cargo install tauri-cli --version 2.13.1 --locked
New-Item -ItemType Directory -Force C:\can | Out-Null

Write-Host "`nDone. This VM's address (use it as HostName in the Mac's ~/.ssh/config):"
Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -notlike '127.*' } | Select-Object -ExpandProperty IPAddress
Write-Host "User: $env:USERNAME"
