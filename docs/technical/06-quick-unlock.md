---
title: Security key and fingerprint unlock
description: WebAuthn PRF (CTAP2 hmac-secret) wrapped around the master key.
order: 6
---
# Security key and fingerprint unlock

## Mechanism

1. The UI asks the authenticator (YubiKey, Touch ID, Windows Hello) to create a credential with the **WebAuthn PRF extension**.
2. The authenticator returns a 32-byte secret after **user verification**. It is never stored.
3. The backend derives `KEK_q = HKDF(secret, salt = vault_id bytes, info = "ctrlaltnotes/v1/quick")` and wraps the master key into the **local** file `quick.json`.
4. To unlock, the UI evaluates the PRF again with the stored credential id and salt; the backend unwraps the master key.

## Binding

The wrap's AAD binds `vault_id`, `cred_id`, `salt`, `rp_id` and `label`. Metadata is validated on read (lengths, characters).

## Rules

* Enrolling requires the **current password** (`verify_password`, throttled).
* Failed quick unlocks share the password back-off.
* `change_password` deletes the slot.
* The slot is device-local and never synced.
* `rpId` is `location.hostname`, so a slot created at `localhost` is shared by all ports of `localhost` (see [Known limits](15-known-limits.md)).

## Platform support

| Host | Status |
|---|---|
| Test host in Chromium (tests only) | Works; tested with Chromium's virtual authenticator |
| Windows app (WebView2) | Expected to work; not run |
| macOS app (WKWebView) | May be blocked: WebAuthn in apps needs signing and entitlements |

| Android app | Fingerprint or face through the Android Keystore (below) |
| iPhone / iPad app | Face ID or Touch ID through the iOS Keychain (below) |

## Phones

A phone's WebView cannot use WebAuthn for the app's own page, so the phone apps fill the same slot another way, in their Rust side (`app/src/phone.rs`). The UI offers it right after a vault is created or opened on the phone, and in Settings → Security. Both platforms accept only the biometric: the phone's PIN, pattern or passcode is **not** accepted instead. The system prompt is in the app's language (`lang`).

### Android: fingerprint or face

With Tauri's official biometric plugin (`tauri-plugin-biometric`, `biometric_cipher`):

1. Setting it up (`quick_enroll_device`, vault unlocked, current password required) makes 32 random bytes: the slot's secret.
2. The Android Keystore encrypts the secret with an AES-256-GCM key that needs a **strong** fingerprint or face for every use. Android deletes the key when a fingerprint or face is added to the phone, so nobody can add their own and get in. The phone's PIN or pattern is **not** accepted instead.
3. The ciphertext (`data;iv`) is stored as the slot's `cred_id`, with `rp_id` `android-keystore`, in the local `quick.json`; the secret then wraps the master key exactly as above.
4. Unlocking (`unlock_quick_device`) asks for the fingerprint or face, the Keystore decrypts the secret, and the Rust side passes it to `unlock_quick`. The secret never reaches the page.

If the key is gone (a fingerprint was added, or the screen lock was removed), unlocking says so; the password and recovery key still work, and the slot can be set up again.

### iPhone and iPad: Face ID or Touch ID

With the app's own small plugin (`app/plugins/files`, Swift; it has no commands the page can call):

1. Setting it up makes the same 32-byte secret and stores it as a Keychain item (a random account name, `kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly`, never synced to iCloud) whose access rule is `.biometryCurrentSet`: iOS releases it only after Face ID or Touch ID, and deletes the item if a face or finger is added or the passcode is removed.
2. The slot's `cred_id` is the account name, with `rp_id` `ios-keychain`.
3. Unlocking first asks for Face ID or Touch ID explicitly (`LAContext`, no passcode button), then reads the item with that same check, so iOS enforces the access rule too and there is one prompt. The explicit check also holds where a Keychain does not enforce access rules (the iOS Simulator, where this was tested with matching and non-matching faces).
4. Removing the slot deletes the item.

## UI

`ui/quick.js` exposes `CANQuick.supported / enroll / getSecret`. Errors (`NotAllowedError`, `NotSupportedError`, `SecurityError`) are translated into plain sentences.
