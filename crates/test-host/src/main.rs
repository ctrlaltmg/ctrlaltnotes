// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! `ctrlaltnotes-test-host`: starts the test host for the browser test suites. Not a product:
//! it runs only when `CTRLALTNOTES_TEST_HOST=1` is set and a vault folder is named, and it never
//! opens a browser. The vault password is created and entered in the page, never on the
//! command line.
#![forbid(unsafe_code)]
use ctrlaltnotes_service::{SyncKind, SyncTarget};
use ctrlaltnotes_test_host::{start, WebConfig};
use std::path::PathBuf;
use std::time::Duration;

const HELP: &str = "\
CtrlAltNotes test host (for the browser test suites; not a product)

USAGE:
    CTRLALTNOTES_TEST_HOST=1 ctrlaltnotes-test-host --vault <DIR> [OPTIONS]

OPTIONS:
    --vault <DIR>         the test vault (required)
    --sync-folder <DIR>   folder mirrored by your cloud client (Proton Drive, iCloud, Dropbox...)
    --sync-file <FILE>    single-file sync target (bundle)
    --port <N>            fixed port (default: random free port)
    --idle-lock <SECS>    auto-lock after this many idle seconds (default 300)
    --phone               act as the phone app (its editor and settings)
    -h, --help            show this help
";

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}\n\n{HELP}");
    std::process::exit(2)
}

fn main() {
    // keep decrypted notes out of crash dumps (see crates/service/src/harden.rs)
    ctrlaltnotes_service::harden_process(true);
    if std::env::var("CTRLALTNOTES_TEST_HOST").as_deref() != Ok("1") {
        eprintln!("ctrlaltnotes-test-host is only for the test suites (set CTRLALTNOTES_TEST_HOST=1).\nCtrlAltNotes itself is the desktop and phone app.");
        std::process::exit(2);
    }
    let mut vault: Option<PathBuf> = None;
    let mut sync: Option<SyncTarget> = None;
    let mut port = 0u16;
    let mut idle = 300u64;
    let mut phone = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |name: &str| {
            args.next()
                .unwrap_or_else(|| fail(&format!("{name} needs a value")))
        };
        match a.as_str() {
            "--vault" => vault = Some(PathBuf::from(val("--vault"))),
            "--sync-folder" => {
                sync = Some(SyncTarget {
                    kind: SyncKind::Folder,
                    path: PathBuf::from(val("--sync-folder")),
                })
            }
            "--sync-file" => {
                sync = Some(SyncTarget {
                    kind: SyncKind::Bundle,
                    path: PathBuf::from(val("--sync-file")),
                })
            }
            "--port" => {
                port = val("--port")
                    .parse()
                    .unwrap_or_else(|_| fail("--port must be 0-65535"))
            }
            "--idle-lock" => {
                idle = val("--idle-lock")
                    .parse()
                    .unwrap_or_else(|_| fail("--idle-lock must be a number"));
                if idle < 10 {
                    fail("--idle-lock must be at least 10 seconds");
                }
            }
            "--phone" => phone = true,
            "-h" | "--help" => {
                print!("{HELP}");
                return;
            }
            other => fail(&format!("unknown option {other}")),
        }
    }
    let vault = vault.unwrap_or_else(|| fail("--vault is required"));
    let running = match start(WebConfig {
        vault_dir: vault.clone(),
        sync,
        port,
        idle_lock: Duration::from_secs(idle),
        kdf: None,
        phone,
    }) {
        Ok(r) => r,
        Err(e) => fail(&format!("could not start the server: {e}")),
    };
    let url = running.url();
    println!("CtrlAltNotes test host is running.\n\n  {url}\n\nVault folder : {}\nAuto-lock    : {idle}s idle\nPress Ctrl+C to quit.", vault.display());
    running.wait();
}
