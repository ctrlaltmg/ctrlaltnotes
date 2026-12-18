// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Phones: the sync file (Android and iOS) and, on iOS, the Keychain item behind Face ID / Touch ID
//! unlock and handwriting to text (Apple Vision, on the device). A phone picker gives a link into another app (Google Drive, iCloud Drive, Files…), not
//! a path. This plugin opens that picker, keeps the permission across
//! restarts, and copies the file to or from a private local copy that the sync engine works on.
//!
//! Security: the plugin has no commands for the web page (no permissions, no JavaScript API);
//! only the app's Rust side calls it. The local paths it copies to and from are chosen by the
//! Rust side, inside the app's own data folder.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, TauriPlugin};
#[cfg(any(target_os = "android", target_os = "ios"))]
use tauri::Manager;
use tauri::Runtime;

/// A picked document: the link (kept by the app, never shown to the page) and its display name.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Picked {
    pub uri: String,
    pub name: String,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod phone {
    use super::Picked;
    use serde::{Deserialize, Serialize};
    use tauri::plugin::PluginHandle;
    use tauri::Runtime;

    pub struct Files<R: Runtime>(pub(crate) PluginHandle<R>);

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct PickArgs<'a> {
        create: bool,
        file_name: &'a str,
    }
    #[derive(Serialize)]
    struct CopyArgs<'a> {
        uri: &'a str,
        path: &'a str,
    }
    #[derive(Serialize)]
    struct UriArgs<'a> {
        uri: &'a str,
    }
    #[derive(Deserialize)]
    struct Copied {
        exists: bool,
    }
    #[derive(Deserialize)]
    struct Done {}

    impl<R: Runtime> Files<R> {
        /// Open an existing document (`create` false) or create a new one. `Ok(None)` = cancelled.
        pub fn pick(&self, create: bool, file_name: &str) -> Result<Option<Picked>, String> {
            #[derive(Deserialize)]
            struct R0 {
                uri: Option<String>,
                name: Option<String>,
            }
            let r: R0 = self
                .0
                .run_mobile_plugin("pick", PickArgs { create, file_name })
                .map_err(|e| e.to_string())?;
            Ok(r.uri.map(|uri| Picked {
                uri,
                name: r.name.unwrap_or_default(),
            }))
        }
        /// Copy the document into `path` (replacing it). `Ok(false)` = the document is empty.
        pub fn copy_in(&self, uri: &str, path: &str) -> Result<bool, String> {
            let r: Copied = self
                .0
                .run_mobile_plugin("copyIn", CopyArgs { uri, path })
                .map_err(|e| e.to_string())?;
            Ok(r.exists)
        }
        /// Replace the document's contents with the file at `path`.
        pub fn copy_out(&self, path: &str, uri: &str) -> Result<(), String> {
            let _: Done = self
                .0
                .run_mobile_plugin("copyOut", CopyArgs { uri, path })
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        /// iOS: can this device use Face ID or Touch ID right now, and which one
        /// (`"face"`, `"touch"` or `"none"`).
        pub fn quick_status(&self) -> Result<(bool, String), String> {
            #[derive(Deserialize)]
            struct St {
                available: bool,
                kind: String,
            }
            let r: St = self
                .0
                .run_mobile_plugin("quickStatus", ())
                .map_err(|e| e.to_string())?;
            Ok((r.available, r.kind))
        }
        /// iOS: keep `secret` in a Keychain item only Face ID / Touch ID (current enrolment) opens.
        pub fn quick_seal(&self, account: &str, secret: &str) -> Result<(), String> {
            #[derive(Serialize)]
            struct A<'a> {
                account: &'a str,
                secret: &'a str,
            }
            let _: Done = self
                .0
                .run_mobile_plugin("quickSeal", A { account, secret })
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        /// iOS: ask for Face ID / Touch ID and read the secret back. The error text contains
        /// `userCancel` when the person cancelled.
        pub fn quick_open(
            &self,
            account: &str,
            reason: &str,
            cancel: &str,
        ) -> Result<String, String> {
            #[derive(Serialize)]
            struct A<'a> {
                account: &'a str,
                reason: &'a str,
                cancel: &'a str,
            }
            #[derive(Deserialize)]
            struct S {
                secret: String,
            }
            let r: S = self
                .0
                .run_mobile_plugin(
                    "quickOpen",
                    A {
                        account,
                        reason,
                        cancel,
                    },
                )
                .map_err(|e| format!("{e:?}"))?;
            Ok(r.secret)
        }
        /// iOS: delete the Keychain item.
        pub fn quick_delete(&self, account: &str) -> Result<(), String> {
            #[derive(Serialize)]
            struct A<'a> {
                account: &'a str,
            }
            let _: Done = self
                .0
                .run_mobile_plugin("quickDelete", A { account })
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        /// iOS: the handwriting in a PNG (standard base64), read by Apple Vision on the device.
        /// `lang` (en, de, es, fr, pt) is a hint.
        pub fn recognize_text(&self, image: &str, lang: &str) -> Result<String, String> {
            #[derive(Serialize)]
            struct A<'a> {
                image: &'a str,
                lang: &'a str,
            }
            #[derive(Deserialize)]
            struct T {
                text: String,
            }
            let r: T = self
                .0
                .run_mobile_plugin("recognizeText", A { image, lang })
                .map_err(|e| e.to_string())?;
            Ok(r.text)
        }
        /// Give back the lasting permission to the document.
        pub fn release(&self, uri: &str) -> Result<(), String> {
            let _: Done = self
                .0
                .run_mobile_plugin("release", UriArgs { uri })
                .map_err(|e| e.to_string())?;
            Ok(())
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub use phone::Files;

#[cfg(any(target_os = "android", target_os = "ios"))]
pub trait FilesExt<R: Runtime> {
    fn can_files(&self) -> &Files<R>;
}

#[cfg(any(target_os = "android", target_os = "ios"))]
impl<R: Runtime, T: Manager<R>> FilesExt<R> for T {
    fn can_files(&self) -> &Files<R> {
        self.state::<Files<R>>().inner()
    }
}

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_can_files);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("can-files")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let handle =
                    _api.register_android_plugin("app.ctrlaltnotes.files", "FilesPlugin")?;
                _app.manage(phone::Files(handle));
            }
            #[cfg(target_os = "ios")]
            {
                let handle = _api.register_ios_plugin(init_plugin_can_files)?;
                _app.manage(phone::Files(handle));
            }
            Ok(())
        })
        .build()
}
