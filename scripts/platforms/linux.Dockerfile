# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Linux x86_64 build and test image, the same base as CI (ubuntu-22.04). Built by
# scripts/platforms/linux.sh; runs under Rosetta on Apple silicon. Every download is pinned and
# checked: Ubuntu packages from the Ubuntu archive, rustup and Node by SHA-256, Python packages by
# hash, Rust crates from crates.io with --locked.
# Docker Official Image (docker.io/library/ubuntu), pinned by digest so the base cannot change under
# us; bump the digest deliberately (docker buildx imagetools inspect ubuntu:22.04).
FROM --platform=linux/amd64 docker.io/library/ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f

ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
# every Ubuntu security update available when the image is built, then the build packages
RUN apt-get update && apt-get upgrade -y --no-install-recommends && apt-get install -y --no-install-recommends \
      ca-certificates curl xz-utils git build-essential pkg-config file \
      libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
      python3 python3-venv rpm \
 && rm -rf /var/lib/apt/lists/*

# rustup 1.29.4 (the pinned compiler from rust-toolchain.toml installs on first use)
ARG RUSTUP_SHA=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/opt/node/bin:$PATH
RUN curl -sSfo /tmp/rustup-init https://static.rust-lang.org/rustup/archive/1.29.4/x86_64-unknown-linux-gnu/rustup-init \
 && echo "$RUSTUP_SHA  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain none \
 && rm /tmp/rustup-init

# Node 22 (the version CI uses), official build
ARG NODE=v26.15.1 NODE_SHA=382e7f8a496c242fcfa2063d23d7904cb5b0629a6cb059e26548f047511e41ae
RUN curl -sSfo /tmp/node.tar.xz https://nodejs.org/dist/$NODE/node-$NODE-linux-x64.tar.xz \
 && echo "$NODE_SHA  /tmp/node.tar.xz" | sha256sum -c - \
 && mkdir /opt/node && tar -xJf /tmp/node.tar.xz -C /opt/node --strip-components=1 && rm /tmp/node.tar.xz

# Playwright and Chromium, pinned by hash (tests/requirements.txt targets this Python 3.10)
COPY tests/requirements.txt /tmp/requirements.txt
# browsers in a shared, read-only place: installed as root, used by the unprivileged builder
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/ms-playwright
RUN python3 -m venv /opt/venv \
 && /opt/venv/bin/pip install --require-hashes --no-deps -r /tmp/requirements.txt \
 && /opt/venv/bin/python -m playwright install --with-deps chromium \
 && /opt/venv/bin/python -m pip uninstall -q -y pip setuptools   # installers only; nothing runs them later

# the compiler pinned by the repository, and the Tauri CLI pinned like CI
COPY rust-toolchain.toml /tmp/tc/rust-toolchain.toml
ARG TAURI_CLI=2.13.1
RUN cd /tmp/tc && rustup toolchain install && cargo install tauri-cli --version "$TAURI_CLI" --locked \
 && rm -rf /opt/cargo/registry /tmp/tc

# The TypeScript checker, from its lockfile, installed now; then npm itself is removed: it is only an
# installer, and the npm bundled with Node carries known vulnerabilities (its tar) before any fix
# reaches npm. The tests use /opt/ui-check/node_modules and never need npm.
COPY tools/ui-check/package.json tools/ui-check/package-lock.json /opt/ui-check/
RUN cd /opt/ui-check && npm ci --ignore-scripts --no-audit --no-fund \
 && rm -rf /opt/node/lib/node_modules/npm /opt/node/lib/node_modules/corepack \
           /opt/node/bin/npm /opt/node/bin/npx /opt/node/bin/corepack

RUN useradd -m builder && mkdir -p /work /target /opt/cargo/registry && chown builder /work /target /opt/cargo/registry \
 && chmod -R a+rwX /opt/cargo /opt/rustup
USER builder
WORKDIR /work
