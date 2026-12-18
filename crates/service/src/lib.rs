// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! The application backend, written once and used by BOTH front ends:
//!   * `ctrlaltnotes-test-host` (test suites only, never released: HTTP -> `Service::dispatch`)
//!   * `app`                 (native macOS / Windows / Linux apps: IPC -> `Service::dispatch`)
//!
//! Every UI action is a command name + JSON arguments. Commands that need a file-system path
//! (join a cloud vault, choose the sync target, export) receive that path from the *host*
//! (a native OS dialog in the desktop app), never from the JSON sent by the UI, so a
//! compromised page can never make the backend read or write arbitrary files.
#![forbid(unsafe_code)]

pub mod contract;
mod harden;
pub use harden::harden_process;

use ctrlaltnotes_core::crypto::{b64d, b64d_max, b64e, KdfParams};
use ctrlaltnotes_core::fsutil::{mkdir_private, read_capped, write_atomic};
use ctrlaltnotes_core::json::{canonical, vs, JMap};
use ctrlaltnotes_core::policy;
use ctrlaltnotes_core::quick::{self, QuickMeta};
use ctrlaltnotes_core::vault::FolderNode;
use ctrlaltnotes_core::{
    apply_sync, bundle_plan, join_from_bundle, plan_sync, scan_remote, sync_folder, BundleSync,
    NoteEntry, SyncPlan, SyncReport, Tree, Vault, VaultError,
};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// Errors as seen by a front end. `wire()` is the exact string sent to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    Locked,
    /// Too many failed unlocks; retry after N seconds.
    Throttled(u64),
    /// The user dismissed a native dialog.
    Cancelled,
    NotFound,
    Bad(String),
    Internal,
}

impl ApiError {
    pub fn wire(&self) -> String {
        match self {
            ApiError::Locked => "locked".to_string(),
            ApiError::Throttled(n) => format!("throttled:{n}"),
            ApiError::Cancelled => "cancelled".to_string(),
            ApiError::NotFound => "not found".to_string(),
            ApiError::Bad(m) => m.clone(),
            ApiError::Internal => "internal error".to_string(),
        }
    }
}

impl From<VaultError> for ApiError {
    fn from(e: VaultError) -> Self {
        let m = e.to_string();
        if m == "vault is locked" {
            ApiError::Locked
        } else {
            ApiError::Bad(m)
        }
    }
}

fn bad() -> ApiError {
    ApiError::Bad("invalid input".to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncKind {
    Folder,
    Bundle,
}

impl SyncKind {
    fn name(self) -> &'static str {
        match self {
            SyncKind::Folder => "folder",
            SyncKind::Bundle => "bundle",
        }
    }
    fn parse(s: &str) -> Option<SyncKind> {
        match s {
            "folder" => Some(SyncKind::Folder),
            "bundle" => Some(SyncKind::Bundle),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncTarget {
    pub kind: SyncKind,
    pub path: PathBuf,
}

pub struct ServiceConfig {
    /// Where the local encrypted vault lives.
    pub vault_dir: PathBuf,
    /// Where the sync target choice is remembered (desktop). `None` = not persisted.
    pub settings_path: Option<PathBuf>,
    /// Host can show native pickers (desktop app). The web host cannot.
    pub can_pick_paths: bool,
    /// Running on a phone (iOS, Android): reported to the UI, which adapts.
    pub mobile: bool,
    /// Fixed sync target (web host, from launch flags). Overrides persisted settings.
    pub sync_override: Option<SyncTarget>,
    pub idle_lock: Duration,
    /// Tests use a cheaper KDF. `None` = production default (Argon2id 64 MiB / t=3 / p=4).
    pub kdf: Option<KdfParams>,
    /// App-wide state that is not tied to one vault: the colour theme and the vault folder the
    /// user chose instead of `vault_dir` (desktop). `None` = nothing persisted (web, tests).
    /// Settings of a chosen vault live next to this file in `vaults/<hash>.json`.
    pub app_state_path: Option<PathBuf>,
}

/// Interface languages the UI ships (`system` = follow the operating system, the default).
/// Must match the tables in `ui/lang/`.
pub const LANGUAGES: &[&str] = &["system", "en", "pt", "es", "fr", "de"];

fn language_ok(l: &str) -> Option<&'static str> {
    LANGUAGES.iter().copied().find(|x| *x == l)
}

/// Colour theme of the UI. Dark is the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    System,
}

impl Theme {
    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::System => "system",
        }
    }
    pub fn parse(s: &str) -> Option<Theme> {
        match s {
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            "system" => Some(Theme::System),
            _ => None,
        }
    }
}

impl ServiceConfig {
    pub fn new(vault_dir: PathBuf) -> ServiceConfig {
        ServiceConfig {
            vault_dir,
            settings_path: None,
            can_pick_paths: false,
            mobile: false,
            sync_override: None,
            idle_lock: Duration::from_secs(300),
            kdf: None,
            app_state_path: None,
        }
    }

    /// Settings file for a vault the user picked: `<app state dir>/vaults/<sha256(path)>.json`.
    /// Each vault keeps its own sync target and preferences.
    fn vault_settings_path(&self, dir: &Path) -> Option<PathBuf> {
        let base = self.app_state_path.as_deref()?.parent()?;
        let digest = Sha256::digest(dir.as_os_str().as_encoded_bytes());
        Some(base.join("vaults").join(format!("{}.json", hex16(&digest))))
    }

    /// Load a vault's settings + sync target. The file is not authenticated, so a stored
    /// target gets the same checks as one picked now, or it is dropped.
    fn load_vault_settings(
        &self,
        vault_dir: &Path,
        settings_path: Option<&Path>,
    ) -> (Settings, Option<SyncTarget>) {
        let (stored, settings) = match settings_path {
            Some(p) => load_settings(p),
            None => (None, Settings::default()),
        };
        let stored = stored.filter(|t| sync_path_ok(vault_dir, t.kind, &t.path));
        (settings, self.sync_override.clone().or(stored))
    }
}

/// First 16 bytes of a digest as lowercase hex.
fn hex16(d: &[u8]) -> String {
    d.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// A folder the user may use as a vault: an absolute path to a real directory (not a symlink)
/// that is either empty (a new vault is created there) or already holds a vault.
/// Returns the canonical path.
fn vault_folder_ok(path: &Path) -> Result<PathBuf, ApiError> {
    let refuse = |m: &str| Err(ApiError::Bad(m.to_string()));
    if !path.is_absolute() {
        return refuse("choose a folder");
    }
    match std::fs::symlink_metadata(path) {
        Ok(md) if md.file_type().is_dir() => {}
        _ => return refuse("choose a folder"),
    }
    let Ok(dir) = path.canonicalize() else {
        return refuse("choose a folder");
    };
    if let Ok(md) = std::fs::symlink_metadata(dir.join("vault.json")) {
        return if md.file_type().is_file() {
            Ok(dir)
        } else {
            refuse("not a CtrlAltNotes vault")
        };
    }
    // No vault yet: only an empty folder (hidden files such as .DS_Store are ignored), so a
    // vault is never scattered into Documents or a home folder by mistake.
    let Ok(mut entries) = std::fs::read_dir(&dir) else {
        return refuse("choose a folder");
    };
    let busy = entries.any(|e| {
        e.map(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .unwrap_or(true)
    });
    if busy {
        return refuse("choose an empty folder or one that already holds a CtrlAltNotes vault");
    }
    Ok(dir)
}

fn same_place(a: &Path, b: &Path) -> bool {
    let c = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    c(a) == c(b)
}

fn load_app_state(path: &Path) -> (Theme, &'static str, Option<PathBuf>) {
    let Ok(raw) = read_capped(path, 16384) else {
        return (Theme::Dark, "system", None);
    };
    let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&raw) else {
        return (Theme::Dark, "system", None);
    };
    let language = m
        .get("language")
        .and_then(|t| t.as_str())
        .and_then(language_ok)
        .unwrap_or("system");
    let theme = m
        .get("theme")
        .and_then(|t| t.as_str())
        .and_then(Theme::parse)
        .unwrap_or(Theme::Dark);
    let dir = m
        .get("vault_dir")
        .and_then(|d| d.as_str())
        .map(PathBuf::from);
    (theme, language, dir)
}

/// User preferences (not secret). Stored in the settings file next to the sync target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Sync automatically (default on; only has an effect when a sync target is set).
    pub auto_sync: bool,
    /// Seconds between automatic syncs.
    pub sync_interval: u64,
    /// Show the rendered Markdown next to the editor and update it while typing.
    pub live_preview: bool,
    /// Show the formatting toolbar (bold, italic, ...).
    pub toolbar: bool,
    /// Show the "Today" button that opens (or creates) the daily note.
    pub daily_note: bool,
    /// What the main window shows right after unlocking: `blank` (nothing selected) or
    /// `last` (the most recently edited note).
    pub start_note: String,
    /// Idle time in seconds before the vault locks itself: `0` = never, otherwise 60..=7200.
    /// `None` = not chosen yet, use the host's default (`Config::idle_lock`).
    pub auto_lock: Option<u64>,
    /// Phones: lock when the app leaves the screen (another app, the home screen, the app
    /// switcher): `-1` = off, `0` = at once, otherwise after this many seconds away.
    /// `None` = not chosen yet: at once on a phone, off on a computer.
    pub leave_lock: Option<i64>,
}

/// Accepted values of [`Settings::leave_lock`] in seconds (`-1` = off, `0` = at once).
pub const LEAVE_LOCK_VALUES: [i64; 5] = [-1, 0, 30, 60, 300];

/// A trip away that started while the app itself had a system sheet open (a file picker,
/// the fingerprint or Face ID prompt) is not "leaving the app", up to this long.
const SHEET_TRIP_MAX: Duration = Duration::from_secs(900);

/// Leaving with "at once" still gives the page this long to save the note being typed before
/// the vault locks while the app is away (it always locks on the way back).
const LEAVE_SAVE_TIME: Duration = Duration::from_secs(3);

/// Accepted range of [`Settings::auto_lock`] in seconds (besides `0` = never).
pub const AUTO_LOCK_RANGE: std::ops::RangeInclusive<i64> = 60..=7200;

/// The accepted values of [`Settings::start_note`].
pub const START_NOTE_VALUES: [&str; 2] = ["blank", "last"];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_sync: true,
            sync_interval: 60,
            live_preview: true,
            toolbar: true,
            daily_note: true,
            start_note: "blank".to_string(),
            auto_lock: None,
            leave_lock: None,
        }
    }
}

struct Inner {
    /// The vault folder in use: `cfg.vault_dir`, or one the user picked.
    vault_dir: PathBuf,
    /// Settings file of the vault in use (`None` = not persisted).
    settings_path: Option<PathBuf>,
    theme: Theme,
    language: &'static str,
    settings: Settings,
    vault: Option<Vault>,
    /// Last user activity, on two clocks: `Instant` cannot be moved by changing the time, but
    /// on macOS and iOS it stops while the device sleeps; the wall clock keeps running. The
    /// idle lock fires when EITHER says the limit has passed.
    last: Instant,
    last_wall: SystemTime,
    fails: u32,
    locked_until: Option<Instant>,
    /// Separate throttle for note passwords (a locked note inside an unlocked vault).
    note_fails: u32,
    note_locked_until: Option<Instant>,
    sync: Option<SyncTarget>,
    /// A sync is between its phases (reading the sync folder runs without this lock).
    syncing: bool,
    /// Phones: since when the app has been away from the screen (`None` = in front).
    away: Option<Away>,
    /// The app opened a system sheet (picker, biometric prompt) that may take the screen.
    sheet: bool,
}

/// A trip away from the screen, on both clocks (see `Inner::last`).
struct Away {
    since: Instant,
    wall: SystemTime,
    /// Started while one of the app's own system sheets was open.
    excused: bool,
}

impl Away {
    fn longer_than(&self, limit: Duration) -> bool {
        self.since.elapsed() >= limit
            || SystemTime::now()
                .duration_since(self.wall)
                .is_ok_and(|d| d >= limit)
    }
}

/// Clears `Inner::syncing` however the sync ends.
struct SyncBusy<'a>(&'a Service);

impl Drop for SyncBusy<'_> {
    fn drop(&mut self) {
        self.0.lock_inner().syncing = false;
    }
}

pub struct Service {
    cfg: ServiceConfig,
    inner: Mutex<Inner>,
    /// Where events for the UI go (set by the host; `None` = nobody listening). Separate from
    /// `inner` and called only after `inner` is released, so a slow listener never holds up
    /// the vault.
    events: Mutex<Option<EventSink>>,
}

/// Receives events pushed to the UI: `(name, data)`. Names and data are fixed by the service
/// and never carry note content: `locked` {reason: "idle" | "away" | "user" | "app"}, `background`,
/// `foreground`.
pub type EventSink = Box<dyn Fn(&str, Value) + Send + Sync>;

impl Inner {
    fn touch(&mut self) {
        self.last = Instant::now();
        self.last_wall = SystemTime::now();
    }

    /// Idle for longer than `limit` by either clock. A wall clock set back is ignored (the
    /// monotonic clock still counts); one set forward locks early, which is the safe side.
    fn idle_longer_than(&self, limit: Duration) -> bool {
        self.last.elapsed() > limit
            || SystemTime::now()
                .duration_since(self.last_wall)
                .is_ok_and(|d| d > limit)
    }
}

impl Service {
    pub fn new(cfg: ServiceConfig) -> Arc<Service> {
        let (theme, language, picked) = match cfg.app_state_path.as_deref() {
            Some(p) => load_app_state(p),
            None => (Theme::Dark, "system", None),
        };
        // The app-state file is not authenticated either: a stored folder must pass the same
        // checks as a freshly picked one, or the default vault is used.
        let picked = picked.and_then(|d| vault_folder_ok(&d).ok());
        let (vault_dir, settings_path) = match picked {
            Some(d) => {
                let sp = cfg.vault_settings_path(&d);
                (d, sp)
            }
            None => (cfg.vault_dir.clone(), cfg.settings_path.clone()),
        };
        let (settings, sync) = cfg.load_vault_settings(&vault_dir, settings_path.as_deref());
        let svc = Arc::new(Service {
            cfg,
            inner: Mutex::new(Inner {
                vault_dir,
                settings_path,
                theme,
                language,
                settings,
                vault: None,
                last: Instant::now(),
                last_wall: SystemTime::now(),
                fails: 0,
                locked_until: None,
                note_fails: 0,
                note_locked_until: None,
                sync,
                syncing: false,
                away: None,
                sheet: false,
            }),
            events: Mutex::new(None),
        });
        // Idle auto-lock watchdog. Holds only a Weak reference so dropping the service stops it.
        let weak = Arc::downgrade(&svc);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            match weak.upgrade() {
                Some(s) => s.tick(),
                None => break,
            }
        });
        svc
    }

    fn lock_inner(&self) -> MutexGuard<'_, Inner> {
        // A panic in another thread must not brick the app: recover the guard.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Lock the vault (wipes keys + decrypted content) if idle for too long.
    pub fn tick(&self) {
        let locked = {
            let mut g = self.lock_inner();
            let limit = match g.settings.auto_lock {
                Some(0) => None, // the user chose "never"
                Some(secs) => Some(Duration::from_secs(secs)),
                None => Some(self.cfg.idle_lock),
            };
            if g.vault.is_some() && limit.is_some_and(|l| g.idle_longer_than(l)) {
                Some("idle")
            } else if self.away_too_long(&g, LEAVE_SAVE_TIME) {
                Some("away")
            } else {
                None
            }
            .filter(|_| Self::wipe(&mut g))
        };
        if let Some(reason) = locked {
            self.emit("locked", serde_json::json!({ "reason": reason }));
        }
    }

    /// Phones: seconds away after which the vault locks (`None` = never), from the setting or
    /// the default (at once on a phone, off on a computer).
    fn leave_limit(&self, st: &Settings) -> Option<Duration> {
        let n = st
            .leave_lock
            .unwrap_or(if self.cfg.mobile { 0 } else { -1 });
        u64::try_from(n).ok().map(Duration::from_secs)
    }

    /// An open vault whose app has been away from the screen for longer than the setting
    /// allows (never less than `floor`). A trip that started while the app's own picker or
    /// biometric prompt was open counts only after [`SHEET_TRIP_MAX`].
    fn away_too_long(&self, g: &Inner, floor: Duration) -> bool {
        let (Some(away), Some(limit)) = (g.away.as_ref(), self.leave_limit(&g.settings)) else {
            return false;
        };
        let limit = if away.excused {
            SHEET_TRIP_MAX
        } else {
            limit.max(floor)
        };
        g.vault.is_some() && away.longer_than(limit)
    }

    /// The app is about to open a system sheet of its own (a file picker, a fingerprint or
    /// Face ID prompt) that can take the screen: leaving for it is not leaving the app.
    /// `false` when it is closed (coming back to the front closes it too).
    pub fn system_sheet(&self, open: bool) {
        self.lock_inner().sheet = open;
    }

    /// Lock immediately (window closed, app quitting).
    pub fn lock_now(&self) {
        let locked = Self::wipe(&mut self.lock_inner());
        if locked {
            self.emit("locked", serde_json::json!({ "reason": "app" }));
        }
    }

    /// Wipe keys and decrypted content. True if a vault was open.
    fn wipe(g: &mut Inner) -> bool {
        match g.vault.as_mut() {
            Some(v) => {
                v.lock();
                g.vault = None;
                true
            }
            None => false,
        }
    }

    /// Tests: make the wall clock say the last activity was `ago` earlier, while the monotonic
    /// clock does not move (what a Mac or phone asleep for `ago` looks like).
    #[doc(hidden)]
    pub fn pretend_slept(&self, ago: Duration) {
        let mut g = self.lock_inner();
        g.last_wall = g.last_wall.checked_sub(ago).unwrap_or(g.last_wall);
    }

    /// Tests: make the current trip away from the screen look `ago` longer (wall clock only).
    #[doc(hidden)]
    pub fn pretend_away(&self, ago: Duration) {
        if let Some(a) = self.lock_inner().away.as_mut() {
            a.wall = a.wall.checked_sub(ago).unwrap_or(a.wall);
        }
    }

    /// Where UI events go from now on (replaces any earlier listener; `None` stops them).
    pub fn set_event_sink(&self, sink: Option<EventSink>) {
        *self.events.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    fn emit(&self, name: &str, data: Value) {
        if let Some(f) = self
            .events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            f(name, data);
        }
    }

    /// The app went to the background (phones: another app or the home screen). The UI
    /// saves, covers the note and syncs; time keeps counting toward the idle lock.
    pub fn app_backgrounded(&self) {
        {
            let mut g = self.lock_inner();
            if g.away.is_none() {
                let excused = g.sheet;
                g.away = Some(Away {
                    since: Instant::now(),
                    wall: SystemTime::now(),
                    excused,
                });
            }
        }
        self.emit("background", Value::Object(Map::new()));
    }

    /// The app is in front again. A vault idle for longer than the limit meanwhile is locked
    /// now, before the UI shows anything (the watchdog may not have run while suspended).
    /// With "lock when leaving the app" on, a trip away longer than the setting locks too.
    pub fn app_foregrounded(&self) {
        let left = {
            let mut g = self.lock_inner();
            let gone = self.away_too_long(&g, Duration::ZERO) && Self::wipe(&mut g);
            g.away = None;
            g.sheet = false;
            gone
        };
        if left {
            self.emit("locked", serde_json::json!({ "reason": "away" }));
        }
        self.tick();
        self.emit("foreground", Value::Object(Map::new()));
    }

    /// Phones: the app keeps its private copy of the sync file inside its own container, whose
    /// absolute path can change when the app is reinstalled or updated (iOS does this). Points
    /// a bundle target at the copy's current path; a folder target, or none, is left alone.
    /// Called by the app shell only, never from the page.
    pub fn repoint_bundle(&self, path: &Path) -> Result<(), ApiError> {
        let mut guard = self.lock_inner();
        let g: &mut Inner = &mut guard;
        match &g.sync {
            Some(t) if t.kind == SyncKind::Bundle && t.path != path => {
                let t = SyncTarget {
                    kind: SyncKind::Bundle,
                    path: path.to_path_buf(),
                };
                self.persist_sync(g, Some(t))
            }
            _ => Ok(()),
        }
    }

    pub fn can_pick_paths(&self) -> bool {
        self.cfg.can_pick_paths
    }

    fn vault_exists(g: &Inner) -> bool {
        g.vault_dir.join("vault.json").exists()
    }

    fn check_throttle(g: &Inner) -> Result<(), ApiError> {
        if let Some(until) = g.locked_until {
            let now = Instant::now();
            if now < until {
                return Err(ApiError::Throttled((until - now).as_secs() + 1));
            }
        }
        Ok(())
    }

    fn record_unlock_result<T>(g: &mut Inner, r: &Result<T, VaultError>) {
        match r {
            Ok(_) => {
                g.fails = 0;
                g.locked_until = None;
            }
            Err(e) if e.is_auth() => {
                g.fails += 1;
                if g.fails >= 3 {
                    let secs = (1u64 << (g.fails - 3).min(20)).min(300);
                    g.locked_until = Some(Instant::now() + Duration::from_secs(secs));
                }
            }
            Err(_) => {}
        }
    }

    fn vault_mut(g: &mut Inner) -> Result<&mut Vault, ApiError> {
        match g.vault.as_mut() {
            Some(v) if v.is_unlocked() => Ok(v),
            _ => Err(ApiError::Locked),
        }
    }

    fn set_vault(g: &mut Inner, mut v: Vault) {
        if let Some(old) = g.vault.as_mut() {
            old.lock();
        }
        // the trash empties itself after 30 days; a failure here must not block unlocking
        let _ = v.purge_trash(ctrlaltnotes_core::vault::now_ms());
        g.vault = Some(v);
        // unlocked by someone in front of the app: a trip away before it no longer counts
        g.away = None;
    }

    /// Note passwords get their own back-off (3 free tries, then 1 s, 2 s, 4 s … up to 5 min).
    fn note_password_guess<T>(
        g: &mut Inner,
        f: impl FnOnce(&mut Vault) -> Result<T, VaultError>,
    ) -> Result<T, ApiError> {
        if let Some(until) = g.note_locked_until {
            let now = Instant::now();
            if now < until {
                return Err(ApiError::Throttled((until - now).as_secs() + 1));
            }
        }
        let r = f(Self::vault_mut(g)?);
        match &r {
            Ok(_) => {
                g.note_fails = 0;
                g.note_locked_until = None;
            }
            Err(e) if e.is_auth() => {
                g.note_fails += 1;
                if g.note_fails >= 3 {
                    let secs = (1u64 << (g.note_fails - 3).min(20)).min(300);
                    g.note_locked_until = Some(Instant::now() + Duration::from_secs(secs));
                }
            }
            Err(_) => {}
        }
        Ok(r?)
    }

    /// Make `dir` the vault in use: lock whatever is open, load that vault's own settings and
    /// sync target, remember the choice. The unlock throttle is NOT reset, so switching
    /// folders cannot be used to get more password guesses.
    fn switch_vault(&self, g: &mut Inner, dir: PathBuf) -> Result<(), ApiError> {
        if let Some(v) = g.vault.as_mut() {
            v.lock();
        }
        g.vault = None;
        let settings_path = if dir == self.cfg.vault_dir {
            self.cfg.settings_path.clone()
        } else {
            self.cfg.vault_settings_path(&dir)
        };
        let (settings, sync) = self.cfg.load_vault_settings(&dir, settings_path.as_deref());
        g.vault_dir = dir;
        g.settings_path = settings_path;
        g.settings = settings;
        g.sync = sync;
        self.save_app_state(g)
    }

    fn save_app_state(&self, g: &Inner) -> Result<(), ApiError> {
        let Some(p) = &self.cfg.app_state_path else {
            return Ok(());
        };
        if let Some(dir) = p.parent() {
            mkdir_private(dir)?;
        }
        let mut m = Map::new();
        m.insert("theme".to_string(), vs(g.theme.name()));
        m.insert("language".to_string(), vs(g.language));
        if g.vault_dir != self.cfg.vault_dir {
            let s = g
                .vault_dir
                .to_str()
                .ok_or_else(|| ApiError::Bad("unsupported path".to_string()))?;
            m.insert("vault_dir".to_string(), vs(s));
        }
        write_atomic(p, &canonical(&Value::Object(m)))?;
        Ok(())
    }

    fn persist_sync(&self, g: &mut Inner, target: Option<SyncTarget>) -> Result<(), ApiError> {
        g.sync = target;
        self.save_all(g)
    }

    fn save_all(&self, g: &Inner) -> Result<(), ApiError> {
        if let Some(sp) = &g.settings_path {
            // a fixed (launch-flag) target is never written to the settings file
            let t = if self.cfg.sync_override.is_some() {
                None
            } else {
                g.sync.as_ref()
            };
            save_settings(sp, t, &g.settings)?;
        }
        Ok(())
    }

    /// Sync in phases so the app stays responsive: the vault is locked only to plan the sync
    /// and to merge the result. Listing, reading and authenticating the sync folder (or bundle),
    /// which can be slow on a cloud drive, run without the lock. One sync at a time.
    fn sync_now(&self, a: &JMap) -> Result<Value, ApiError> {
        enum Phase {
            Folder(SyncPlan),
            Bundle(BundleSync, SyncPlan),
        }
        // automatic background sync runs on a timer and must not keep an idle vault unlocked
        let auto = a.get("auto") == Some(&Value::Bool(true));
        let phase = {
            let mut guard = self.lock_inner();
            let g: &mut Inner = &mut guard;
            if !auto {
                g.touch();
            }
            let target = g
                .sync
                .clone()
                .ok_or_else(|| ApiError::Bad("no sync target configured".to_string()))?;
            if g.syncing {
                return Err(ApiError::Bad("a sync is already running".to_string()));
            }
            let v = Self::vault_mut(g)?;
            let phase = match target.kind {
                SyncKind::Folder => Phase::Folder(plan_sync(v, &target.path, true)?),
                SyncKind::Bundle => {
                    let (b, p) = bundle_plan(v, &target.path)?;
                    Phase::Bundle(b, p)
                }
            };
            g.syncing = true;
            phase
        };
        let _busy = SyncBusy(self);
        let (scan, bundle) = match phase {
            Phase::Folder(p) => (scan_remote(p)?, None),
            Phase::Bundle(b, p) => (b.scan(p)?, Some(b)),
        };
        let rep: SyncReport = {
            let mut guard = self.lock_inner();
            // locked (or another vault opened) meanwhile: nothing is merged
            apply_sync(Self::vault_mut(&mut guard)?, scan)?
        };
        if let Some(b) = bundle {
            b.finish()?;
        }
        Ok(obj(vec![
            ("pushed", num(rep.pushed.len() as i64)),
            ("pulled", num(rep.pulled.len() as i64)),
            ("conflicts", num(rep.conflicts.len() as i64)),
            ("errors", num(rep.errors.len() as i64)),
            ("rolled_back", num(rep.rolled_back.len() as i64)),
            ("unchanged", num(rep.unchanged as i64)),
            ("merged", num(rep.merged.len() as i64)),
            ("purged", num(rep.purged as i64)),
            ("trashed_missing", num(rep.trashed_missing.len() as i64)),
        ]))
    }

    /// Execute one UI command. `host_path` is a path chosen by the HOST (native dialog); it is
    /// never taken from `args`.
    pub fn dispatch(
        &self,
        cmd: &str,
        args: &Value,
        host_path: Option<&Path>,
    ) -> Result<Value, ApiError> {
        let a: &JMap = args.as_object().ok_or_else(bad)?;
        contract::check(cmd, a)?;
        if cmd == "sync_now" {
            return self.sync_now(a);
        }
        let mut guard = self.lock_inner();
        let g: &mut Inner = &mut guard;
        // `status` is polled by the UI and automatic background sync (`sync_now` with
        // `auto: true`) runs on a timer: neither may keep an idle vault unlocked.
        let background =
            cmd == "status" || (cmd == "sync_now" && a.get("auto") == Some(&Value::Bool(true)));
        if !background {
            g.touch();
        }
        match cmd {
            "status" => Ok(self.status(g)),
            "touch" => Ok(ok()),
            "system_sheet" => {
                g.sheet = a.get("open") != Some(&Value::Bool(false));
                Ok(ok())
            }

            "create_vault" => {
                if Self::vault_exists(g) {
                    return Err(ApiError::Bad("vault already exists".to_string()));
                }
                let pw = req_str(a, "password")?;
                policy::check_new_password(pw)?;
                let (v, recovery) = Vault::create(&g.vault_dir, pw, self.cfg.kdf)?;
                Self::set_vault(g, v);
                Ok(obj(vec![("recovery_key", vs(&recovery))]))
            }
            "unlock" => {
                Self::check_throttle(g)?;
                let pw = opt_str(a, "password")?;
                let rec = opt_str(a, "recovery")?;
                let r = Vault::unlock(&g.vault_dir, pw, rec);
                Self::record_unlock_result(g, &r);
                Self::set_vault(g, r?);
                Ok(ok())
            }
            "join_vault" => {
                Self::check_throttle(g)?;
                if Self::vault_exists(g) {
                    return Err(ApiError::Bad("vault already exists".to_string()));
                }
                let kind = SyncKind::parse(req_str(a, "kind")?).ok_or_else(bad)?;
                let path =
                    host_path.ok_or_else(|| ApiError::Bad("not available here".to_string()))?;
                let pw = req_str(a, "password")?;
                let r = match kind {
                    SyncKind::Folder => Vault::join(&g.vault_dir, path, pw).and_then(|mut v| {
                        sync_folder(&mut v, path)?;
                        Ok(v)
                    }),
                    SyncKind::Bundle => join_from_bundle(&g.vault_dir, path, pw),
                };
                Self::record_unlock_result(g, &r);
                let v = r?;
                Self::set_vault(g, v);
                self.persist_sync(
                    g,
                    Some(SyncTarget {
                        kind,
                        path: path.to_path_buf(),
                    }),
                )?;
                Ok(ok())
            }
            // ---- app-wide preference and the vault folder (both allowed while locked)
            "set_theme" => {
                g.theme = Theme::parse(req_str(a, "theme")?).ok_or_else(bad)?;
                self.save_app_state(g)?;
                Ok(ok())
            }
            "set_language" => {
                g.language = language_ok(req_str(a, "language")?).ok_or_else(bad)?;
                self.save_app_state(g)?;
                Ok(ok())
            }
            "open_vault_folder" => {
                if !self.cfg.can_pick_paths {
                    return Err(ApiError::Bad("not available here".to_string()));
                }
                if g.vault.as_ref().is_some_and(|v| v.is_unlocked()) {
                    return Err(ApiError::Bad("lock the vault first".to_string()));
                }
                let path =
                    host_path.ok_or_else(|| ApiError::Bad("not available here".to_string()))?;
                let dir = vault_folder_ok(path)?;
                // picking the default folder by hand is the same as going back to it
                let dir = if same_place(&dir, &self.cfg.vault_dir) {
                    self.cfg.vault_dir.clone()
                } else {
                    dir
                };
                // the cloud copy is a sync target, not a working vault
                if g.sync.as_ref().is_some_and(|t| same_place(&t.path, &dir)) {
                    return Err(ApiError::Bad(
                        "this folder is your sync target; choose another folder".to_string(),
                    ));
                }
                self.switch_vault(g, dir)?;
                Ok(ok())
            }
            "use_default_vault" => {
                if !self.cfg.can_pick_paths {
                    return Err(ApiError::Bad("not available here".to_string()));
                }
                if g.vault.as_ref().is_some_and(|v| v.is_unlocked()) {
                    return Err(ApiError::Bad("lock the vault first".to_string()));
                }
                let d = self.cfg.vault_dir.clone();
                self.switch_vault(g, d)?;
                Ok(ok())
            }

            "lock" => {
                // the UI that asked shows the lock screen itself: no event needed
                Self::wipe(g);
                Ok(ok())
            }
            "rotate_key" => {
                Self::vault_mut(g)?; // must be unlocked
                if g.syncing {
                    return Err(ApiError::Bad("wait for the sync to finish".to_string()));
                }
                // the password is a guess here too: same throttle as unlocking
                Self::check_throttle(g)?;
                let r = Self::vault_mut(g)?.rotate_master_key(req_str(a, "password")?, None);
                Self::record_unlock_result(g, &r);
                r?;
                let rec = Self::vault_mut(g)?
                    .new_recovery_key()
                    .unwrap_or("")
                    .to_string();
                Ok(obj(vec![("recovery_key", vs(&rec))]))
            }
            "change_password" => {
                Self::vault_mut(g)?; // must be unlocked
                let new = req_str(a, "new")?;
                let old = req_str(a, "old")?;
                policy::check_new_password(new)?;
                // `old` is a password guess: it shares the unlock throttle so this command
                // cannot be used as a free oracle by someone at an unlocked, unattended session.
                Self::check_throttle(g)?;
                let r = Self::vault_mut(g)?.change_password(old, new, None);
                Self::record_unlock_result(g, &r);
                r?;
                let v = Self::vault_mut(g)?;
                let rec = v.new_recovery_key().unwrap_or("").to_string();
                Ok(obj(vec![("recovery_key", vs(&rec))]))
            }

            "tree" => Ok(tree_value(&Self::vault_mut(g)?.list_tree()?)),
            "get_note" => {
                let n = Self::vault_mut(g)?.get_note(req_str(a, "id")?)?;
                Ok(obj(vec![
                    ("id", vs(&n.id)),
                    ("title", vs(&n.title)),
                    ("body", vs(&n.body)),
                    ("parent", opt_value(&n.parent)),
                    ("created", num(n.created)),
                    ("modified", num(n.modified)),
                    ("pinned", Value::Bool(n.pinned)),
                    ("favorite", Value::Bool(n.favorite)),
                    ("archived", Value::Bool(n.archived)),
                    ("trashed", Value::Bool(n.trashed)),
                    ("locked", Value::Bool(n.locked)),
                    ("open", Value::Bool(n.open)),
                ]))
            }
            "create_note" => {
                let id = Self::vault_mut(g)?.create_note(
                    opt_str(a, "title")?.unwrap_or(""),
                    opt_str(a, "body")?.unwrap_or(""),
                    opt_id(a, "parent")?,
                )?;
                Ok(obj(vec![("id", vs(&id))]))
            }
            "create_folder" => {
                let id = Self::vault_mut(g)?
                    .create_folder(opt_str(a, "name")?.unwrap_or(""), opt_id(a, "parent")?)?;
                Ok(obj(vec![("id", vs(&id))]))
            }
            "update_note" => {
                Self::vault_mut(g)?.update_note(
                    req_str(a, "id")?,
                    opt_str(a, "body")?,
                    opt_str(a, "title")?,
                )?;
                Ok(ok())
            }
            "rename_folder" => {
                Self::vault_mut(g)?.rename_folder(req_str(a, "id")?, req_str(a, "name")?)?;
                Ok(ok())
            }
            "move_item" => {
                Self::vault_mut(g)?.move_item(req_str(a, "id")?, opt_id(a, "parent")?)?;
                Ok(ok())
            }
            "delete_item" => {
                Self::vault_mut(g)?.delete(req_str(a, "id")?)?;
                Ok(ok())
            }
            "search" => {
                let q: String = req_str(a, "query")?.chars().take(200).collect();
                let hits = Self::vault_mut(g)?.search(&q)?;
                Ok(Value::Array(hits.iter().map(entry_value).collect()))
            }

            // ---- pin / favourite / archive
            "set_note_flags" => {
                let flag = |k: &str| match a.get(k) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::Bool(b)) => Ok(Some(*b)),
                    _ => Err(bad()),
                };
                let (p, f, ar) = (flag("pinned")?, flag("favorite")?, flag("archived")?);
                Self::vault_mut(g)?.set_note_flags(req_id(a, "id")?, p, f, ar)?;
                Ok(ok())
            }
            "archive" => {
                let v = Self::vault_mut(g)?.list_archive()?;
                Ok(Value::Array(v.iter().map(entry_value).collect()))
            }

            // ---- trash
            "trash_item" => {
                Self::vault_mut(g)?.trash(req_id(a, "id")?)?;
                Ok(ok())
            }
            "restore_item" => {
                Self::vault_mut(g)?.restore(req_id(a, "id")?)?;
                Ok(ok())
            }
            "trash" => {
                let v = Self::vault_mut(g)?.list_trash()?;
                Ok(Value::Array(
                    v.iter()
                        .map(|e| {
                            obj(vec![
                                ("id", vs(&e.id)),
                                ("type", vs(&e.kind)),
                                ("title", vs(&e.title)),
                                ("trashed", num(e.trashed)),
                            ])
                        })
                        .collect(),
                ))
            }
            "delete_forever" => {
                Self::vault_mut(g)?.delete_forever(req_id(a, "id")?)?;
                Ok(ok())
            }
            "empty_trash" => {
                let n = Self::vault_mut(g)?.empty_trash()?;
                Ok(obj(vec![("count", num(n as i64))]))
            }

            // ---- note history
            "revisions" => {
                let v = Self::vault_mut(g)?.list_revisions(req_id(a, "id")?)?;
                Ok(Value::Array(
                    v.iter()
                        .map(|r| {
                            obj(vec![
                                ("id", vs(&r.id)),
                                ("created", num(r.created)),
                                ("title", vs(&r.title)),
                                ("chars", num(r.chars as i64)),
                            ])
                        })
                        .collect(),
                ))
            }
            "get_revision" => {
                let (title, body) = Self::vault_mut(g)?.get_revision(req_id(a, "id")?)?;
                Ok(obj(vec![("title", vs(&title)), ("body", vs(&body))]))
            }
            "restore_revision" => {
                let note = Self::vault_mut(g)?.restore_revision(req_id(a, "id")?)?;
                Ok(obj(vec![("id", vs(&note))]))
            }

            // ---- attachments
            "add_attachment" => {
                let data = b64d_max(req_str(a, "data")?, 6 * 1024 * 1024)
                    .map_err(|_| ApiError::Bad("attachments can be at most 4 MB".to_string()))?;
                let name: String = req_str(a, "name")?.chars().take(200).collect();
                let e = Self::vault_mut(g)?.add_attachment(req_id(a, "note")?, &name, &data)?;
                Ok(attachment_value(&e))
            }
            "attachments" => {
                let v = Self::vault_mut(g)?.list_attachments(req_id(a, "note")?)?;
                Ok(Value::Array(v.iter().map(attachment_value).collect()))
            }
            "get_attachment" => {
                let (name, mime, data) = Self::vault_mut(g)?.get_attachment(req_id(a, "id")?)?;
                Ok(obj(vec![
                    ("name", vs(&name)),
                    ("mime", vs(&mime)),
                    ("data", vs(&b64e(&data))),
                ]))
            }
            // Desktop: the host shows a native "Save as" dialog and passes the chosen path.
            "save_attachment" => {
                let path =
                    host_path.ok_or_else(|| ApiError::Bad("not available here".to_string()))?;
                if same_place(path, &g.vault_dir) || path.starts_with(&g.vault_dir) {
                    return Err(ApiError::Bad(
                        "choose a place outside the vault folder".to_string(),
                    ));
                }
                let (_, _, data) = Self::vault_mut(g)?.get_attachment(req_id(a, "id")?)?;
                write_atomic(path, &data)?;
                Ok(ok())
            }
            "remove_attachment" => {
                Self::vault_mut(g)?.remove_attachment(req_id(a, "id")?)?;
                Ok(ok())
            }

            // ---- a second password on one note
            "lock_note" => {
                let pw = req_str(a, "password")?;
                Self::vault_mut(g)?.lock_note(req_id(a, "id")?, pw)?;
                Ok(ok())
            }
            "open_note" => {
                let (id, pw) = (req_id(a, "id")?, req_str(a, "password")?);
                Self::note_password_guess(g, |v| v.open_locked_note(id, pw))?;
                Ok(ok())
            }
            "close_note" => {
                Self::vault_mut(g)?.close_locked_note(req_id(a, "id")?);
                Ok(ok())
            }
            "remove_note_lock" => {
                let (id, pw) = (req_id(a, "id")?, req_str(a, "password")?);
                Self::note_password_guess(g, |v| v.unlock_note_permanently(id, pw))?;
                Ok(ok())
            }

            // ---- tags, links, graph (computed in memory)
            "tags" => {
                let v = Self::vault_mut(g)?.tags()?;
                Ok(Value::Array(
                    v.iter()
                        .map(|(t, n)| obj(vec![("tag", vs(t)), ("count", num(*n as i64))]))
                        .collect(),
                ))
            }
            "tag_notes" => {
                let tag: String = req_str(a, "tag")?.chars().take(80).collect();
                let v = Self::vault_mut(g)?.notes_with_tag(&tag)?;
                Ok(Value::Array(v.iter().map(entry_value).collect()))
            }
            "backlinks" => {
                let v = Self::vault_mut(g)?.backlinks(req_id(a, "id")?)?;
                Ok(Value::Array(v.iter().map(entry_value).collect()))
            }
            "resolve_link" => {
                let title: String = req_str(a, "title")?.chars().take(200).collect();
                let id = Self::vault_mut(g)?.resolve_link(&title)?;
                Ok(obj(vec![("id", opt_value(&id))]))
            }
            "graph" => {
                let gr = Self::vault_mut(g)?.graph()?;
                Ok(obj(vec![
                    (
                        "nodes",
                        Value::Array(
                            gr.nodes
                                .iter()
                                .map(|(id, t, n)| {
                                    obj(vec![
                                        ("id", vs(id)),
                                        ("title", vs(t)),
                                        ("links", num(*n as i64)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    (
                        "edges",
                        Value::Array(
                            gr.edges
                                .iter()
                                .map(|(x, y)| Value::Array(vec![vs(x), vs(y)]))
                                .collect(),
                        ),
                    ),
                ]))
            }

            // ---- import: the page reads the files the user picked and sends their text
            "import_files" => {
                let list = match a.get("files") {
                    Some(Value::Array(l)) if l.len() <= 5000 => l,
                    _ => return Err(bad()),
                };
                let mut files = Vec::with_capacity(list.len());
                for f in list {
                    let m = f.as_object().ok_or_else(bad)?;
                    let path: String = req_str(m, "path")?.chars().take(1000).collect();
                    files.push((path, req_str(m, "text")?.to_string()));
                }
                let name = opt_str(a, "folder")?.unwrap_or("Imported");
                let into = opt_id(a, "into")?;
                let r = Self::vault_mut(g)?.import_files(name, into, &files)?;
                let refs = r
                    .refs
                    .iter()
                    .map(|(id, l)| {
                        let pairs = l
                            .iter()
                            .map(|(a, b)| Value::Array(vec![vs(a), vs(b)]))
                            .collect();
                        obj(vec![("note", vs(id)), ("refs", Value::Array(pairs))])
                    })
                    .collect();
                Ok(obj(vec![
                    ("notes", num(r.notes as i64)),
                    ("folders", num(r.folders as i64)),
                    ("skipped", num(r.skipped as i64)),
                    ("folder", opt_value(&r.folder_id)),
                    ("refs", Value::Array(refs)),
                ]))
            }
            // a file an imported note links to (images, PDFs …): becomes its attachment
            "import_attachment" => {
                let data = b64d_max(req_str(a, "data")?, 6 * 1024 * 1024)
                    .map_err(|_| ApiError::Bad("attachments can be at most 4 MB".to_string()))?;
                let name: String = req_str(a, "name")?.chars().take(200).collect();
                let links: Vec<String> = match a.get("links") {
                    Some(Value::Array(l)) if l.len() <= 500 => l
                        .iter()
                        .map(|x| x.as_str().map(String::from).ok_or_else(bad))
                        .collect::<Result<_, _>>()?,
                    _ => return Err(bad()),
                };
                let e = Self::vault_mut(g)?.attach_imported(
                    req_id(a, "note")?,
                    &links,
                    &name,
                    &data,
                )?;
                Ok(attachment_value(&e))
            }

            "set_sync" => {
                let kind = SyncKind::parse(req_str(a, "kind")?).ok_or_else(bad)?;
                let path =
                    host_path.ok_or_else(|| ApiError::Bad("not available here".to_string()))?;
                if self.cfg.sync_override.is_some() {
                    return Err(ApiError::Bad(
                        "sync target is fixed for this session".to_string(),
                    ));
                }
                Self::check_sync_path(g, kind, path)?;
                self.persist_sync(
                    g,
                    Some(SyncTarget {
                        kind,
                        path: path.to_path_buf(),
                    }),
                )?;
                Ok(ok())
            }
            "clear_sync" => {
                if self.cfg.sync_override.is_some() {
                    return Err(ApiError::Bad(
                        "sync target is fixed for this session".to_string(),
                    ));
                }
                self.persist_sync(g, None)?;
                Ok(ok())
            }
            "export_markdown" => {
                let path =
                    host_path.ok_or_else(|| ApiError::Bad("not available here".to_string()))?;
                let sel = parse_ids(a)?;
                let n = Self::vault_mut(g)?.export_selected(path, sel.as_ref())?;
                Ok(obj(vec![("count", num(n as i64))]))
            }
            // Web version: the browser cannot choose a folder, so the selection comes back as a
            // download (one .md, or a .zip) and the browser saves it to the Downloads folder.
            "export_download" => {
                let sel = parse_ids(a)?;
                let entries = Self::vault_mut(g)?.export_entries(sel.as_ref())?;
                let files: Vec<&(String, Vec<u8>)> =
                    entries.iter().filter(|(n, _)| !n.ends_with('/')).collect();
                // notes only (attachments travel along in the zip)
                let count = files.iter().filter(|(n, _)| n.ends_with(".md")).count();
                let (name, mime, bytes) = if entries.len() == 1 && files.len() == 1 {
                    (files[0].0.clone(), "text/markdown", files[0].1.clone())
                } else {
                    let secs = (ctrlaltnotes_core::vault::now_ms() / 1000).max(0);
                    let day = civil_date(secs);
                    (
                        format!("ctrlaltnotes-export-{day}.zip"),
                        "application/zip",
                        ctrlaltnotes_core::zip::build(&entries, secs)?,
                    )
                };
                Ok(obj(vec![
                    ("name", vs(&name)),
                    ("mime", vs(mime)),
                    ("count", num(count as i64)),
                    ("data", vs(&ctrlaltnotes_core::crypto::b64e(&bytes))),
                ]))
            }

            "set_settings" => {
                Self::vault_mut(g)?;
                let mut st = g.settings.clone();
                for (k, v) in a.iter() {
                    match (k.as_str(), v) {
                        ("auto_sync", Value::Bool(b)) => st.auto_sync = *b,
                        ("live_preview", Value::Bool(b)) => st.live_preview = *b,
                        ("toolbar", Value::Bool(b)) => st.toolbar = *b,
                        ("daily_note", Value::Bool(b)) => st.daily_note = *b,
                        ("start_note", Value::String(x))
                            if START_NOTE_VALUES.contains(&x.as_str()) =>
                        {
                            st.start_note = x.clone()
                        }
                        ("auto_lock", n) => {
                            let n = n.as_i64().ok_or_else(bad)?;
                            if n != 0 && !AUTO_LOCK_RANGE.contains(&n) {
                                return Err(bad());
                            }
                            st.auto_lock = Some(n as u64);
                        }
                        ("sync_interval", n) => {
                            let n = n.as_i64().ok_or_else(bad)?;
                            if !(15..=3600).contains(&n) {
                                return Err(bad());
                            }
                            st.sync_interval = n as u64;
                        }
                        ("leave_lock", n) => {
                            let n = n.as_i64().ok_or_else(bad)?;
                            if !LEAVE_LOCK_VALUES.contains(&n) {
                                return Err(bad());
                            }
                            st.leave_lock = Some(n);
                        }
                        _ => return Err(bad()),
                    }
                }
                g.settings = st;
                self.save_all(g)?;
                Ok(ok())
            }

            // ---- quick unlock (security key / fingerprint via WebAuthn PRF)
            "quick_info" => Ok(match quick::info(&g.vault_dir)? {
                Some(m) => obj(vec![
                    ("enrolled", Value::Bool(true)),
                    ("cred_id", vs(&m.cred_id)),
                    ("salt", vs(&m.salt)),
                    ("rp_id", vs(&m.rp_id)),
                    ("label", vs(&m.label)),
                ]),
                None => obj(vec![("enrolled", Value::Bool(false))]),
            }),
            "quick_enroll" => {
                let password = req_str(a, "password")?;
                let secret = b64d(req_str(a, "secret")?).map_err(|_| bad())?;
                let meta = QuickMeta {
                    cred_id: req_str(a, "cred_id")?.to_string(),
                    salt: req_str(a, "salt")?.to_string(),
                    rp_id: req_str(a, "rp_id")?.to_string(),
                    label: opt_str(a, "label")?.unwrap_or("Security key").to_string(),
                };
                meta.validate()?;
                // adding a way in requires proving you know the password right now; the guess
                // is throttled like any unlock attempt
                Self::check_throttle(g)?;
                let r = Self::vault_mut(g)?.verify_password(password);
                Self::record_unlock_result(g, &r);
                r?;
                Self::vault_mut(g)?.quick_enroll(&secret, &meta)?;
                Ok(ok())
            }
            // handled by the phone app shell before they get here (see app/src/android.rs)
            "quick_enroll_device" | "unlock_quick_device" => {
                Err(ApiError::Bad("not available here".to_string()))
            }
            // handwriting to text: only the iPhone / iPad app shell answers it, on the device
            // (app/src/phone.rs); nothing here reads or sends the picture
            "recognize_ink" => Err(ApiError::Bad(
                "handwriting recognition is not available on this device".to_string(),
            )),
            "quick_remove" => {
                Self::vault_mut(g)?.quick_remove()?;
                Ok(ok())
            }
            "unlock_quick" => {
                Self::check_throttle(g)?;
                let secret = b64d(req_str(a, "secret")?).map_err(|_| bad())?;
                let r = Vault::unlock_quick(&g.vault_dir, &secret);
                Self::record_unlock_result(g, &r);
                Self::set_vault(g, r?);
                Ok(ok())
            }
            _ => Err(ApiError::NotFound),
        }
    }

    fn status(&self, g: &Inner) -> Value {
        let (sync, label) = match &g.sync {
            Some(t) => (
                vs(t.kind.name()),
                vs(&t
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()),
            ),
            None => (Value::Null, Value::Null),
        };
        obj(vec![
            ("exists", Value::Bool(Self::vault_exists(g))),
            (
                "unlocked",
                Value::Bool(g.vault.as_ref().is_some_and(|v| v.is_unlocked())),
            ),
            ("sync", sync),
            ("sync_label", label),
            ("can_pick", Value::Bool(self.cfg.can_pick_paths)),
            ("mobile", Value::Bool(self.cfg.mobile)),
            // handwriting to text on this device (the iPhone / iPad app shell sets it)
            ("ink_text", Value::Bool(false)),
            ("theme", vs(g.theme.name())),
            ("language", vs(g.language)),
            (
                "vault_custom",
                Value::Bool(g.vault_dir != self.cfg.vault_dir),
            ),
            (
                "vault_label",
                vs(&g
                    .vault_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()),
            ),
            (
                "idle_lock",
                num(g
                    .settings
                    .auto_lock
                    .unwrap_or(self.cfg.idle_lock.as_secs().max(1)) as i64),
            ),
            (
                "quick",
                Value::Bool(matches!(quick::info(&g.vault_dir), Ok(Some(_)))),
            ),
            (
                "settings",
                settings_value(
                    &g.settings,
                    self.cfg.idle_lock.as_secs().max(1),
                    if self.cfg.mobile { 0 } else { -1 },
                ),
            ),
        ])
    }

    /// The sync target must not be (or live inside) the local vault directory.
    fn check_sync_path(g: &Inner, kind: SyncKind, path: &Path) -> Result<(), ApiError> {
        if sync_path_ok(&g.vault_dir, kind, path) {
            Ok(())
        } else {
            Err(ApiError::Bad(
                "choose an existing location outside the local vault".to_string(),
            ))
        }
    }
}

/// A sync target must not be (or live inside) the local vault directory, and a folder target
/// must already exist as a real directory.
fn sync_path_ok(vault_dir: &Path, kind: SyncKind, path: &Path) -> bool {
    let vault = vault_dir
        .canonicalize()
        .unwrap_or_else(|_| vault_dir.to_path_buf());
    let probe = if kind == SyncKind::Folder {
        path.to_path_buf()
    } else {
        path.parent().map(|p| p.to_path_buf()).unwrap_or_default()
    };
    let probe = probe.canonicalize().unwrap_or(probe);
    if probe.starts_with(&vault) {
        return false;
    }
    !(kind == SyncKind::Folder && !path.is_dir())
}

/// `ids` argument of the export commands: absent/null = everything, else 32-hex ids.
fn parse_ids(a: &JMap) -> Result<Option<std::collections::HashSet<String>>, ApiError> {
    match a.get("ids") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) if items.len() <= 100_000 => {
            let mut set = std::collections::HashSet::new();
            for i in items {
                match i.as_str() {
                    Some(x) if ctrlaltnotes_core::crypto::is_hex32(x) => {
                        set.insert(x.to_string());
                    }
                    _ => return Err(bad()),
                }
            }
            Ok(Some(set))
        }
        _ => Err(bad()),
    }
}

/// YYYY-MM-DD (UTC) for a unix timestamp.
fn civil_date(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

// ------------------------------------------------------------ JSON helpers
fn ok() -> Value {
    obj(vec![("ok", Value::Bool(true))])
}

fn num(n: i64) -> Value {
    ctrlaltnotes_core::json::vi(n)
}

fn obj(items: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in items {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

fn opt_value(s: &Option<String>) -> Value {
    match s {
        Some(x) => vs(x),
        None => Value::Null,
    }
}

fn req_str<'a>(a: &'a JMap, k: &str) -> Result<&'a str, ApiError> {
    match a.get(k) {
        Some(Value::String(s)) => Ok(s.as_str()),
        _ => Err(bad()),
    }
}

fn opt_str<'a>(a: &'a JMap, k: &str) -> Result<Option<&'a str>, ApiError> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        _ => Err(bad()),
    }
}

/// Required id: must look like a 32-hex object id.
fn req_id<'a>(a: &'a JMap, k: &str) -> Result<&'a str, ApiError> {
    match req_str(a, k)? {
        s if ctrlaltnotes_core::crypto::is_hex32(s) => Ok(s),
        _ => Err(bad()),
    }
}

fn attachment_value(e: &ctrlaltnotes_core::vault::AttachmentEntry) -> Value {
    obj(vec![
        ("id", vs(&e.id)),
        ("name", vs(&e.name)),
        ("mime", vs(&e.mime)),
        ("bytes", num(e.bytes as i64)),
    ])
}

/// Optional id: must look like a 32-hex object id.
fn opt_id<'a>(a: &'a JMap, k: &str) -> Result<Option<&'a str>, ApiError> {
    match opt_str(a, k)? {
        Some(s) if !ctrlaltnotes_core::crypto::is_hex32(s) => Err(bad()),
        other => Ok(other),
    }
}

fn entry_value(n: &NoteEntry) -> Value {
    obj(vec![
        ("id", vs(&n.id)),
        ("title", vs(&n.title)),
        ("modified", num(n.modified)),
        ("pinned", Value::Bool(n.pinned)),
        ("favorite", Value::Bool(n.favorite)),
        ("locked", Value::Bool(n.locked)),
        ("archived", Value::Bool(n.archived)),
    ])
}

fn folder_value(f: &FolderNode) -> Value {
    obj(vec![
        ("id", vs(&f.id)),
        ("name", vs(&f.name)),
        (
            "folders",
            Value::Array(f.folders.iter().map(folder_value).collect()),
        ),
        (
            "notes",
            Value::Array(f.notes.iter().map(entry_value).collect()),
        ),
    ])
}

fn tree_value(t: &Tree) -> Value {
    obj(vec![
        (
            "folders",
            Value::Array(t.folders.iter().map(folder_value).collect()),
        ),
        (
            "notes",
            Value::Array(t.notes.iter().map(entry_value).collect()),
        ),
        (
            "favorites",
            Value::Array(t.favorites.iter().map(entry_value).collect()),
        ),
    ])
}

/// Serialise a response exactly as sent to the UI (sorted keys, ASCII only).
pub fn to_json(v: &Value) -> String {
    String::from_utf8_lossy(&canonical(v)).into_owned()
}

// ------------------------------------------------------------ settings persistence
fn settings_value(st: &Settings, default_lock_secs: u64, default_leave: i64) -> Value {
    obj(vec![
        ("auto_sync", Value::Bool(st.auto_sync)),
        ("sync_interval", num(st.sync_interval as i64)),
        ("live_preview", Value::Bool(st.live_preview)),
        ("toolbar", Value::Bool(st.toolbar)),
        ("daily_note", Value::Bool(st.daily_note)),
        ("start_note", vs(&st.start_note)),
        (
            "auto_lock",
            num(st.auto_lock.unwrap_or(default_lock_secs) as i64),
        ),
        ("leave_lock", num(st.leave_lock.unwrap_or(default_leave))),
    ])
}

fn load_settings(path: &Path) -> (Option<SyncTarget>, Settings) {
    let mut st = Settings::default();
    let Ok(raw) = read_capped(path, 65536) else {
        return (None, st);
    };
    let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
        return (None, st);
    };
    let Some(m) = v.as_object() else {
        return (None, st);
    };
    if let Some(Value::Bool(b)) = m.get("auto_sync") {
        st.auto_sync = *b;
    }
    if let Some(Value::Bool(b)) = m.get("live_preview") {
        st.live_preview = *b;
    }
    if let Some(Value::Bool(b)) = m.get("toolbar") {
        st.toolbar = *b;
    }
    if let Some(Value::Bool(b)) = m.get("daily_note") {
        st.daily_note = *b;
    }
    if let Some(x) = m.get("start_note").and_then(|x| x.as_str()) {
        if START_NOTE_VALUES.contains(&x) {
            st.start_note = x.to_string();
        }
    }
    if let Some(n) = m.get("auto_lock").and_then(|n| n.as_i64()) {
        if n == 0 || AUTO_LOCK_RANGE.contains(&n) {
            st.auto_lock = Some(n as u64);
        }
    }
    if let Some(n) = m.get("sync_interval").and_then(|n| n.as_i64()) {
        if (15..=3600).contains(&n) {
            st.sync_interval = n as u64;
        }
    }
    if let Some(n) = m.get("leave_lock").and_then(|n| n.as_i64()) {
        if LEAVE_LOCK_VALUES.contains(&n) {
            st.leave_lock = Some(n);
        }
    }
    let target = (|| {
        let kind = SyncKind::parse(m.get("sync_kind")?.as_str()?)?;
        let p = m.get("sync_path")?.as_str()?;
        Some(SyncTarget {
            kind,
            path: PathBuf::from(p),
        })
    })();
    (target, st)
}

fn save_settings(path: &Path, t: Option<&SyncTarget>, st: &Settings) -> Result<(), ApiError> {
    if let Some(dir) = path.parent() {
        mkdir_private(dir)?;
    }
    let mut m = Map::new();
    if let Some(t) = t {
        let p = t
            .path
            .to_str()
            .ok_or_else(|| ApiError::Bad("unsupported path".to_string()))?;
        m.insert("sync_kind".to_string(), vs(t.kind.name()));
        m.insert("sync_path".to_string(), vs(p));
    }
    m.insert("auto_sync".to_string(), Value::Bool(st.auto_sync));
    m.insert("sync_interval".to_string(), num(st.sync_interval as i64));
    m.insert("live_preview".to_string(), Value::Bool(st.live_preview));
    m.insert("toolbar".to_string(), Value::Bool(st.toolbar));
    m.insert("daily_note".to_string(), Value::Bool(st.daily_note));
    m.insert("start_note".to_string(), vs(&st.start_note));
    if let Some(n) = st.auto_lock {
        m.insert("auto_lock".to_string(), num(n as i64));
    }
    if let Some(n) = st.leave_lock {
        m.insert("leave_lock".to_string(), num(n));
    }
    write_atomic(path, &canonical(&Value::Object(m)))?;
    Ok(())
}
