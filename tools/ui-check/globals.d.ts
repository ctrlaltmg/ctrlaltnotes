// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
// What the classic scripts (api.js, md.js, viz.js, ink.js, import.js, quick.js) put on `window` for the
// interface modules, and the error shape the service returns.

/** An error from the service (made by api.js): `code` is `locked`, `throttled`, `cancelled` or `error`. */
interface ApiError extends Error {
  code: string;
  /** Seconds to wait, for `throttled`. */
  retry: number;
  /** HTTP status from the test host, 0 in the apps. */
  status: number;
}

interface Window {
  CAN: {
    /** Run one service command (see crates/service/src/contract.rs). */
    call(cmd: string, args?: Record<string, unknown>): Promise<any>;
    /** Inside the app (Tauri) rather than the test host. */
    native: boolean;
    /** Receive backend events (app only); false where there are none (the test host). */
    onEvent(fn: (event: string, data: any) => void): boolean;
  };
  renderMarkdown(src: string, opts?: Record<string, unknown>): DocumentFragment;
  safeHref(href: string): string | null;
  CANViz: Record<string, (...a: any[]) => any>;
  CANInk: any;
  CANImport: Record<string, (...a: any[]) => any>;
  CANQuick: {
    supported(): boolean;
    enroll(...a: any[]): Promise<any>;
    getSecret(info: any): Promise<string>;
  };
  __TAURI__?: any;
}
