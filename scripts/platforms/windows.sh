#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Windows, locally, in a Windows 11 VM (UTM, Parallels or VMware) or on a Windows PC, over SSH.
#
#   scripts/platforms/windows.sh key    make this Mac's key for the VM (~/.ssh/ctrlaltnotes_vm)
#   scripts/platforms/windows.sh serve  offer windows-setup.ps1 to a UTM VM for 15 minutes (one file, on
#                                       UTM's private shared network only) and print the command to fetch it
#   scripts/platforms/windows.sh check  is the VM reachable, and are its tools in place?
#   scripts/platforms/windows.sh run    copy this working copy to the VM (tracked and new files, never
#                                       ignored ones such as vaults or keys), run the fast checks, the
#                                       browser suites and build the NSIS installer; the installer
#                                       comes back to .local/artifacts/windows
#
# The VM is the SSH host "ctrlaltnotes-win" (or $CAN_WIN). Add it to ~/.ssh/config:
#   Host ctrlaltnotes-win
#     HostName <the VM's address, printed by windows-setup.ps1>
#     User <the VM's user>
#     IdentityFile ~/.ssh/ctrlaltnotes_vm
#     IdentitiesOnly yes
set -euo pipefail
cd "$(dirname "$0")/../.."
host="${CAN_WIN:-ctrlaltnotes-win}"
key="$HOME/.ssh/ctrlaltnotes_vm"

case "${1:-run}" in
  key)
    if [ ! -f "$key" ]; then
      ssh-keygen -q -t ed25519 -N "" -C "ctrlaltnotes-vm" -f "$key"   # used only for the local build VM
    fi
    echo "Key ready: $key.pub. Next, with the VM running: scripts/platforms/windows.sh serve"
    ;;
  serve)
    [ -f "$key.pub" ] || { echo "run scripts/platforms/windows.sh key first" >&2; exit 1; }
    ip="$(ifconfig | awk '/inet 192\.168\.64\./{print $2; exit}')"
    [ -n "$ip" ] || { echo "UTM's shared network is not up: start the VM first" >&2; exit 1; }
    dir="$(mktemp -d)"; trap 'rm -rf "${dir:?}"' EXIT
    cp scripts/platforms/windows-setup.ps1 "$dir/"
    echo "In the VM, open PowerShell as Administrator and run these three lines:"
    echo "  Set-ExecutionPolicy -Scope Process Bypass -Force"
    echo "  iwr http://$ip:8719/windows-setup.ps1 -OutFile \$env:TEMP\windows-setup.ps1"
    echo "  & \$env:TEMP\windows-setup.ps1 -PublicKey \"$(cat "$key.pub")\""
    echo "(serving for 15 minutes; Ctrl-C to stop sooner)"
    cd "$dir" && timeout 900 python3 -m http.server 8719 --bind "$ip" || true
    ;;
  check)
    if ! ssh-keygen -F "$(ssh -G "$host" 2>/dev/null | awk '/^hostname /{print $2}')" >/dev/null; then
      echo "This Mac does not know the VM's host key yet. In the VM (PowerShell) run:" >&2
      echo "  ssh-keygen -lf C:\\ProgramData\\ssh\\ssh_host_ed25519_key.pub" >&2
      echo "then here: ssh $host  and answer yes only if the SHA256 fingerprints match." >&2
      exit 1
    fi
    ssh -o BatchMode=yes -o ConnectTimeout=5 "$host" \
      'git --version; rustup --version; node --version; python --version; cargo tauri --version' ;;
  run)
    ssh -o BatchMode=yes -o ConnectTimeout=5 "$host" 'exit 0' \
      || { echo "cannot reach the Windows VM \"$host\": start it, or see the top of this script" >&2; exit 1; }
    snap="$(mktemp -d)"; trap 'rm -rf "${snap:?}"' EXIT
    # no macOS metadata (._* files, extended attributes) in the snapshot
    git ls-files -co --exclude-standard -z | COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs --null -T - -cf "$snap/src.tar"
    echo "== copying the working copy to the VM"
    scp -q "$snap/src.tar" scripts/platforms/windows-run.ps1 "$host:C:/can/"
    echo "== running on Windows"
    ssh "$host" 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\can\windows-run.ps1'
    out=.local/artifacts/windows; rm -rf "${out:?}"; mkdir -p "$out"
    scp -q "$host:C:/can/out/*" "$out/"
    ls -l "$out"
    echo "Windows: tests and browser suites passed; installer in $out"
    ;;
  *) echo "usage: scripts/platforms/windows.sh key|check|run" >&2; exit 2 ;;
esac
