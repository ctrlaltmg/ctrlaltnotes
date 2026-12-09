// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Process hardening run first thing by the desktop app and the web host.
//!
//! An unlocked vault keeps decrypted notes and the master key in memory. A crash must not write
//! that memory to disk as a core dump, and on Linux other programs of the same user must not be
//! able to attach a debugger and read it.

/// Turn off core dumps (Unix) and, when `no_debugger` is set, mark the process non-dumpable
/// (Linux). Failures are ignored: the app still works, it is only less hardened. Returns what
/// was applied, for the log.
///
/// The desktop app passes `no_debugger = false` for now: its Linux web view starts helper
/// processes, and that combination has not been tested yet.
pub fn harden_process(no_debugger: bool) -> Vec<&'static str> {
    #[allow(unused_mut)]
    let mut done = Vec::new();
    let _ = no_debugger; // only used on Linux
    #[cfg(unix)]
    {
        use rustix::process::{setrlimit, Resource, Rlimit};
        let none = Rlimit {
            current: Some(0),
            maximum: Some(0),
        };
        if setrlimit(Resource::Core, none).is_ok() {
            done.push("no core dumps");
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use rustix::process::{set_dumpable_behavior, DumpableBehavior};
        // also blocks ptrace and /proc/<pid>/mem from other non-root processes of this user
        if no_debugger && set_dumpable_behavior(DumpableBehavior::NotDumpable).is_ok() {
            done.push("not dumpable");
        }
    }
    done
}

#[cfg(test)]
mod tests {
    #[test]
    fn core_dumps_are_off_after_hardening() {
        let done = super::harden_process(true);
        #[cfg(unix)]
        {
            assert!(done.contains(&"no core dumps"));
            let r = rustix::process::getrlimit(rustix::process::Resource::Core);
            assert_eq!(r.current, Some(0));
            assert_eq!(r.maximum, Some(0));
        }
        #[cfg(target_os = "linux")]
        assert!(done.contains(&"not dumpable"));
        #[cfg(not(unix))]
        assert!(done.is_empty());
    }
}
