// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
// What the classic scripts (api.js, md.js, viz.js, import.js, quick.js) put on `window` for the
// interface modules, and the error shape the service returns.

/** An error from the service (made by api.js): `code` is `locked`, `throttled`, `cancelled` or `error`. */
interface ApiError extends Error {
  code: string;
  /** Seconds to wait, for `throttled`. */
  retry: number;
  /** HTTP status in the web version, 0 in the desktop app. */
  status: number;
}

interface Window {
  CAN: {
    /** Run one service command (see crates/service/src/contract.rs). */
    call(cmd: string, args?: Record<string, unknown>): Promise<any>;
    /** Inside the desktop app (Tauri) rather than the web version. */
    native: boolean;
  };
  renderMarkdown(src: string, opts?: Record<string, unknown>): DocumentFragment;
  safeHref(href: string): string | null;
  CANViz: Record<string, (...a: any[]) => any>;
  CANImport: Record<string, (...a: any[]) => any>;
  CANQuick: {
    supported(): boolean;
    enroll(...a: any[]): Promise<any>;
    getSecret(info: any): Promise<string>;
  };
  /** A translation of the interface text (see ui/i18n.js); none by default. */
  CANStrings?: Record<string, string>;
  __TAURI__?: any;
}
