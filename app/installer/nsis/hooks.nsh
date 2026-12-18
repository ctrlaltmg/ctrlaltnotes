; SPDX-License-Identifier: AGPL-3.0-only
; SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
;
; Small changes to Tauri's Windows installer (tauri.conf.json > bundle > windows > nsis > installerHooks).
; Tauri includes this file near the top of its installer script, before its pages are defined.

; The app icon sits at the right of the header band, with the page title on the left.
!define MUI_HEADERIMAGE_RIGHT

; Finish page: "Run CtrlAltNotes" stays ticked; the desktop shortcut is offered but not ticked
; (the app is always in the Start menu). Silent and /P installs keep Tauri's behaviour.
!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!macroend
