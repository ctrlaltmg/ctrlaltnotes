---
title: Test host
description: The localhost server the browser test suites drive. Not a product and never released.
order: 7
---
# Test host

`crates/test-host/` is a tiny, dependency-free (`std` only) HTTP/1.1 server that serves `ui/` and passes each command to the same `Service` the apps use. It exists **only so the browser test suites can drive the interface**: a test browser cannot drive the apps' own windows. CtrlAltNotes is released only as the desktop app (macOS, Windows, Linux) and the phone app (iOS, Android); the test host is never built for a release or offered for download. Until 0.1.0-alpha.3 it was shipped as the "web version" (`ctrlaltnotes-web`).

It is still hardened as if it were exposed, because it holds a real (test) vault while the tests run.

## Running it (tests only)

```bash
cargo build --release -p ctrlaltnotes-test-host
CTRLALTNOTES_TEST_HOST=1 ./target/release/ctrlaltnotes-test-host --vault /tmp/test-vault [OPTIONS]
```

It refuses to start without `CTRLALTNOTES_TEST_HOST=1` and a `--vault`, and it never opens a browser.

| Option | Meaning |
|---|---|
| `--vault <DIR>` | The test vault (required) |
| `--sync-folder <DIR>` | Folder sync target |
| `--sync-file <FILE>` | Single-file (bundle) sync target |
| `--port <N>` | Fixed port (default: random free port) |
| `--idle-lock <SECS>` | Auto-lock after this many idle seconds (default 300, minimum 10) |
| `--phone` | Act as the phone app: its live-preview editor, keyboard formatting bar and phone settings (used by `tests/e2e_phone.py`) |

The vault password is **never** a command-line argument; it is created in the page. Preferences are stored next to the vault folder.

## What it prints

`http://localhost:PORT/#<64 hex token>`. The token is in the **fragment**, so the browser never sends it; `api.js` moves it into memory and clears the address bar.

## Protections

| Threat | Control |
|---|---|
| Other machines | Binds `127.0.0.1` and best-effort `[::1]` on the same port |
| Other local pages / DNS rebinding | `Host` pinned to `127.0.0.1:PORT` or `localhost:PORT`; `Origin` must match when present |
| Other local processes | 256-bit launch token, constant-time compare |
| Token leakage via `ps` | No browser is started by the host, so the token is never on a command line |
| CSRF | JSON-only `POST` with a bearer token; no cookies; no CORS headers ever |
| XSS | CSP `default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' blob:`; no inline script or style (`blob:` only for attachment images decrypted in memory) |
| Request smuggling | No chunked encoding, single `Content-Length`, no obsolete folding, no pipelining |
| Resource exhaustion | Header ≤ 16 KiB, body ≤ 6 MiB, ≤ 32 connections, per-read and whole-request deadline (slowloris) |
| Path attacks | No API accepts a path; paths come only from launch flags |

Static files (`/`, `app.css`, the interface modules, `md.js`, `viz.js`, `import.js`, `api.js`, `quick.js`, logos and icons) are compiled into the binary. A test checks that every script and style sheet in `ui/` is served.

## Not covered

* The token is the only credential once the vault is unlocked: it is printed for the test runner only.
* Windows exclusive port binding is not used.
