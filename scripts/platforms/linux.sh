#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Linux x86_64, locally, in a container (Docker Desktop, OrbStack or Colima): the fast checks, the
# browser suites and the deb, rpm and AppImage packages, from exactly the files in this working
# copy (tracked and new, never ignored files such as vaults or keys). The container has no access
# to the host's files; packages are copied out to .local/artifacts/linux.
set -euo pipefail
cd "$(dirname "$0")/../.."
command -v docker >/dev/null || { echo "needs Docker Desktop, OrbStack or Colima" >&2; exit 1; }
docker info >/dev/null 2>&1 || { echo "the container runtime is not running (open Docker Desktop)" >&2; exit 1; }

image=ctrlaltnotes-linux:$(cat scripts/platforms/linux.Dockerfile tests/requirements.txt rust-toolchain.toml tools/ui-check/package-lock.json | shasum -a 256 | cut -c1-12)
mkdir -p .local/state && echo "$image" > .local/state/linux-image   # older images are removed after the run
if ! docker image inspect "$image" >/dev/null 2>&1; then
  echo "== building the Linux image (once; about 20 minutes under emulation)"
  docker build --platform linux/amd64 -t "$image" -f scripts/platforms/linux.Dockerfile .
fi

out=.local/artifacts/linux; rm -rf "${out:?}"; mkdir -p "$out"
# named volumes keep the crate cache and build output between runs, so later runs are incremental
git ls-files -co --exclude-standard -z | COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs --null -T - -cf - | docker run --rm -i --platform linux/amd64 \
  -v ctrlaltnotes-linux-target:/target -v ctrlaltnotes-linux-cargo:/opt/cargo/registry \
  -v "$PWD/$out":/out -e CARGO_TARGET_DIR=/target -e PYTHON=/opt/venv/bin/python -e APPIMAGE_EXTRACT_AND_RUN=1 \
  -e CAN_SLOW_FACTOR="$( [ "$(uname -m)" = arm64 ] && echo 3 || echo 1 )" \
  -e STATUS_DIR=/tmp/status "$image" bash -c '
    set -euo pipefail
    tar -xf - -C /work && cd /work
    ln -s /opt/ui-check/node_modules tools/ui-check/node_modules   # installed in the image (no npm there)
    git init -q && git add -A && git -c user.name=t -c user.email=t@localhost commit -qm snapshot
    scripts/test.sh fast
    scripts/test.sh browser
    echo "== deb, rpm and AppImage"
    (cd app && cargo tauri build --bundles deb,rpm)
    # Tauri caches linuxdeploy and its AppImage plugin (kept on the build volume). Under x86_64
    # emulation on Apple silicon an AppImage cannot be started (the "AI\2" marker in its ELF header
    # makes binfmt refuse it), so where the first attempt fails, the cached tools lose that marker
    # and run as plain programs; on real x86_64 machines and in CI the first attempt succeeds.
    export XDG_CACHE_HOME=/target/xdg-cache
    if ! (cd app && cargo tauri build --bundles appimage); then
      find "$XDG_CACHE_HOME/tauri" -type f -name "*.AppImage" | while read -r f; do
        [ "$(od -An -tx1 -j8 -N3 "$f" | tr -d " ")" = 414902 ] && printf "\0\0\0" | dd of="$f" bs=1 seek=8 count=3 conv=notrunc status=none
      done
      (cd app && cargo tauri build --bundles appimage)
    fi
    find /target/release/bundle -path "*/tools" -prune -o -type f \( -name "*.deb" -o -name "*.rpm" -o -name "*.AppImage" \) -exec cp {} /out/ \;
    ls -l /out'
# the build image must have no known high or critical vulnerability that has a fix
echo "== vulnerability scan of the build image"
if command -v trivy >/dev/null; then
  trivy image --quiet --scanners vuln --severity HIGH,CRITICAL --ignore-unfixed --exit-code 1 "$image"
elif docker scout version >/dev/null 2>&1; then
  docker scout cves --only-severity critical,high --only-fixed --exit-code "local://$image"
else
  echo "no scanner: brew install trivy (or sign in to Docker Desktop for Docker Scout)" >&2; exit 1
fi
echo "Linux: tests and browser suites passed, image scan clean; packages in $out"
