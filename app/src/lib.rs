// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! CtrlAltNotes native app (macOS, Windows, Linux, and from the same code iOS and Android). A
//! thin Tauri shell around `ctrlaltnotes-service`. Everything is self-contained: the encrypted vault
//! lives in the app's own data folder, there is no server, no port and no command line.
//!
//! Security notes:
//!   * The UI talks to the backend through ONE command, `rpc(cmd, args)`, and receives
//!     events (vault locked, app sent to the background) through `events(channel)`: a channel
//!     to its own command, so the window still has no core Tauri permissions.
//!   * File-system choices (join a cloud vault, sync target, export) are made in native OS
//!     dialogs opened HERE, in Rust. The path never travels through the web page, so a
//!     compromised page can only ask the user to pick a location, never name one.
//!   * The window CSP allows no remote content and no inline script/style.
//!   * Keys are wiped when the window closes or the app exits (and on idle, by the service).
//!   * Phones: no folder pickers (they give links into other apps, not paths), so path-taking
//!     commands are refused there; the service hides those features. The exceptions are
//!     for the sync file and fingerprint / face unlock, both handled in `phone.rs` (Android and iOS).
#![forbid(unsafe_code)]

#[cfg(mobile)]
mod phone;

use ctrlaltnotes_service::{ApiError, Service, ServiceConfig};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, RunEvent, State, WindowEvent};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;

/// Phones have no path pickers: nothing is ever chosen (the service refuses those commands).
#[cfg(mobile)]
fn host_path(_: &AppHandle, _: &str, _: &Value) -> Result<Option<PathBuf>, ApiError> {
    Ok(None)
}

/// Open the native dialog a path-taking command needs. `Ok(None)` = command takes no path.
#[cfg(desktop)]
fn host_path(app: &AppHandle, cmd: &str, args: &Value) -> Result<Option<PathBuf>, ApiError> {
    let kind = args
        .get("kind")
        .and_then(|k| k.as_str())
        .unwrap_or("folder");
    let dialog = app.dialog().file();
    let picked = match (cmd, kind) {
        ("join_vault", "bundle") => dialog
            .set_title("Choose your CtrlAltNotes vault file")
            .blocking_pick_file(),
        ("join_vault", _) => dialog
            .set_title("Choose the synced vault folder")
            .blocking_pick_folder(),
        ("set_sync", "bundle") => dialog
            .set_title("Choose or create the sync file")
            .set_file_name("ctrlaltnotes.canb")
            .blocking_save_file(),
        ("set_sync", _) => dialog
            .set_title("Choose the folder your cloud client syncs")
            .blocking_pick_folder(),
        ("open_vault_folder", _) => dialog
            .set_title("Choose a vault folder (an existing vault or an empty folder)")
            .blocking_pick_folder(),
        ("export_markdown", _) => dialog
            .set_title("Export unencrypted Markdown files to…")
            .blocking_pick_folder(),
        ("save_attachment", _) => {
            // the page only suggests a file name; the user chooses the place
            let name: String = args
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("attachment")
                .chars()
                .filter(|c| !"/\\:*?\"<>|".contains(*c) && !c.is_control())
                .take(120)
                .collect();
            dialog
                .set_title("Save the attachment (unencrypted) as…")
                .set_file_name(if name.is_empty() { "attachment" } else { &name })
                .blocking_save_file()
        }
        _ => return Ok(None),
    };
    match picked {
        None => Err(ApiError::Cancelled),
        Some(p) => p
            .into_path()
            .map(Some)
            .map_err(|_| ApiError::Bad("unsupported location".to_string())),
    }
}

/// The only entry point from the UI. Async so the blocking native dialogs never run on the
/// main/UI thread.
#[tauri::command]
async fn rpc(
    app: AppHandle,
    svc: State<'_, Arc<Service>>,
    cmd: String,
    args: Value,
) -> Result<Value, String> {
    let run = || -> Result<Value, ApiError> {
        #[cfg(mobile)]
        if let Some(r) = phone::handle(&app, svc.inner(), &cmd, &args) {
            return r;
        }
        if cmd == "open_vault_folder" {
            // only from the lock screen: never show the picker over an open vault
            let st = svc.dispatch("status", &Value::Object(Default::default()), None)?;
            if st.get("unlocked").and_then(|u| u.as_bool()) == Some(true) {
                return Err(ApiError::Bad("lock the vault first".to_string()));
            }
        }
        if cmd == "export_markdown" || cmd == "save_attachment" {
            // do not even show a dialog if the vault is locked
            let st = svc.dispatch("status", &Value::Object(Default::default()), None)?;
            if st.get("unlocked").and_then(|u| u.as_bool()) != Some(true) {
                return Err(ApiError::Locked);
            }
        }
        let path = host_path(&app, &cmd, &args)?;
        let out = svc.dispatch(&cmd, &args, path.as_deref())?;
        #[cfg(desktop)]
        match cmd.as_str() {
            "set_theme" => window_theme(&app, args.get("theme")),
            "status" => window_theme(&app, out.get("theme")),
            _ => {}
        }
        Ok(out)
    };
    run().map_err(|e| e.wire())
}

/// The title bar follows the app's theme rather than the system's, so a dark app on a light
/// Windows or macOS does not get a white bar. "system" (or anything else) hands it back to the system.
#[cfg(desktop)]
fn window_theme(app: &AppHandle, theme: Option<&Value>) {
    let t = match theme.and_then(Value::as_str) {
        Some("dark") => Some(tauri::Theme::Dark),
        Some("light") => Some(tauri::Theme::Light),
        _ => None,
    };
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_theme(t);
    }
}

/// Events for the UI, pushed as `{event, data}` over the channel the page passes in. A new
/// call replaces the earlier channel (a reloaded page subscribes again).
#[tauri::command]
fn events(svc: State<'_, Arc<Service>>, on_event: Channel<Value>) {
    svc.set_event_sink(Some(Box::new(move |name: &str, data: Value| {
        let _ = on_event.send(serde_json::json!({ "event": name, "data": data }));
    })));
}

/// Linux (WebKitGTK): the DMA-BUF renderer shows a blank or flickering window on many
/// NVIDIA / older Mesa setups. Turn it off unless the user chose a value themselves.
/// Must run before the webview (and any other thread) starts.
#[cfg(target_os = "linux")]
fn linux_webview_env() {
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
}

/// The window may only show the bundled UI. Any attempt to navigate it elsewhere (a link that
/// slipped past the opener, a script, a redirect) is refused, so a remote page can never end up in
/// the window that holds the IPC bridge. External links open in the system browser through the
/// opener plugin instead.
fn navigation_allowed(url: &tauri::Url) -> bool {
    match url.scheme() {
        // macOS / Linux serve the UI from tauri://localhost
        "tauri" => url.host_str() == Some("localhost"),
        // Windows (WebView2) and Android serve it from http(s)://tauri.localhost
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        "about" => url.as_str() == "about:blank",
        _ => false,
    }
}

/// Start the app (desktop `main`, or the entry point iOS and Android call).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // keep decrypted notes out of crash dumps (see crates/service/src/harden.rs)
    ctrlaltnotes_service::harden_process(false);
    #[cfg(target_os = "linux")]
    linux_webview_env();
    let navigation_guard = tauri::plugin::Builder::<tauri::Wry>::new("navigation-guard")
        .on_navigation(|_, url| navigation_allowed(url))
        .build();
    let app = tauri::Builder::default()
        .plugin(navigation_guard)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init());
    #[cfg(target_os = "android")]
    let app = app.plugin(tauri_plugin_biometric::init());
    #[cfg(mobile)]
    let app = app
        .plugin(tauri_plugin_can_files::init())
        .manage(phone::SyncLock::default());
    let app = app
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let mut cfg = ServiceConfig::new(dir.join("vault"));
            cfg.settings_path = Some(dir.join("settings.json"));
            cfg.app_state_path = Some(dir.join("app.json"));
            cfg.can_pick_paths = cfg!(desktop);
            cfg.mobile = cfg!(mobile);
            app.manage(Service::new(cfg));
            Ok(())
        })
        .on_window_event(|window, event| {
            let Some(s) = window.app_handle().try_state::<Arc<Service>>() else {
                return;
            };
            match event {
                WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => s.lock_now(),
                // phones: another app, the home screen or a system sheet came to the front
                #[cfg(mobile)]
                WindowEvent::Suspended => s.app_backgrounded(),
                // and back. On iOS `Suspended` means "resigned active" (a Face ID sheet does
                // that too) while `Resumed` only follows a real trip to the background, so the
                // matching "active again" is `Focused(true)`, which also follows every `Resumed`.
                #[cfg(target_os = "android")]
                WindowEvent::Resumed => s.app_foregrounded(),
                #[cfg(target_os = "ios")]
                WindowEvent::Focused(true) => s.app_foregrounded(),
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![rpc, events])
        .build(tauri::generate_context!())
        .expect("error while building CtrlAltNotes");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(s) = handle.try_state::<Arc<Service>>() {
                s.lock_now();
            }
        }
    });
}
